# What a host's sandbox does for ports and native code

This is for the people who write a host's sandbox (WittyMediaServer's `witty-sandbox`). `witty-host` does the host's half of what is below with no sandbox, so it can be tested.

## Built and designed

- **Built:** the egress proxy (`witty-hostkit`, `egress`). Each module has its own, on a port of this computer, with a secret. It refuses names that aren't in `network.hosts`, and a listed name that leads to this computer or the home network. It can't tell apart sites that share an address behind one name. Each connection shows in WittyStudio. It also takes connections from a listener it is handed (`Egress::serve`), such as a Unix socket or a named pipe.
- **Built, for Windows, Linux and macOS:** the sandbox itself, in the `witty-sandbox` crate, and starting a module in it: `witty-hostkit`'s `contained`, given to the supervisor as `Config::sandbox`. "What each system enforces" and the sections after it say how it works. The interface is the same on each.
- **Designed, not built:** the ports a module lists for the home network, loading only the listed system libraries, and FreeBSD. Where the text below says "is to", it is the design.

## What each system enforces

`Sandbox::layers()` says which of these hold for one sandbox on this computer. It tries the system, and doesn't guess from its version.

| Layer | Windows | Linux with namespaces | Linux without (most containers) | macOS |
|---|---|---|---|---|
| `files`: only what it is given | AppContainer and folder permissions | A file system of its own, and Landlock | Landlock, from version 3 (kernel 6.2) | Seatbelt |
| `network`: only its way out | AppContainer, no capabilities. **Missing** where the Windows Defender Firewall service doesn't run, as that is what holds it. A room can't make a socket at all, and needs no firewall | A network namespace with only a loopback | seccomp: no internet sockets. **Missing** when it has a way out: Landlock holds it to that port's number, but on every computer | Seatbelt: the proxy's port on this computer |
| `sockets`: no other program's local sockets | The pipe says who may open it | Its file system holds only those it is given | Landlock, from version 9 (kernel 7.1). **Missing** before | Seatbelt |
| `programs`: starts none, unless it may | Child-process policy and job | seccomp: threads, no processes | The same | Seatbelt |
| `processes`: can't see, end or change others | AppContainer | A process namespace | Landlock, from version 6 (kernel 6.12), and seccomp | Seatbelt |
| `memory`: a limit | Job, for all it runs together | A cgroup for all together, where the system hands one over; otherwise measured ten times a second and ended when over, with `RLIMIT_DATA` for each program, and no memory that is only a file | The same | Measured ten times a second, and ended when over |
| `rights`: gains none | AppContainer | No capabilities, `no_new_privs`, a list of allowed system calls | The same | Seatbelt |

With `gpu(true)`, `network` is missing on macOS: the system's video coders need its certificate service, and that fetches addresses a certificate names, so a module could make it reach one.

With `Network::Open`, `network` is missing on Linux: it then reaches this computer's own ports too, which Windows and macOS keep from it.

FreeBSD and every other system have no sandbox here, and nothing is started in one. FreeBSD has no filesystem, network or program box for an ordinary account, so a server there refuses modules from other publishers.

### When a layer is missing

**The crate refuses by itself.** `Sandbox::room` and `spawn` give an error that names what is missing, and the supervisor doesn't start the process. A host that runs it all the same says so for each layer, with `Sandbox::without(layer)`. `Sandbox::refused()` lists the layers that keep it from starting. So nothing ever runs with less than its policy without somebody having said so.

What the host does with that:

- A module the administrator hasn't trusted isn't started while `refused()` holds anything. That is the default.
- The administrator may agree to run it, after a warning that says what each missing layer doesn't stop (`Layer::missing()` is that text). The agreement is for that module and those layers. A module with a `high`-risk capability needs a second confirmation.
- The admin screens and `witty doctor` show `layers()`.

**Hostname allowlisting** can't be done by an OS sandbox, which sees addresses. The egress proxy is how `network.hosts` is enforced on every system, not only shown. SDKs set the proxy for their HTTP clients; the sandbox makes the proxy the only route out.

## The same on every system

The host makes a `Sandbox` with what the module may use, checks it with `prepare()`, listens for the module with `contained::listen`, and gives the supervisor `Config::sandbox`. A process that has one is never started without it.

| | What it does |
|---|---|
| `read(path)` | Read, run and load what is in it: the package, the native folder, picked folders |
| `write(path)` | Read and write: the data and cache folders. On Linux and macOS nothing in it can be run |
| `network(Network::Open)` | The network without the proxy: `network` for any host, or `network.listen.lan` |
| `programs(true)` | It may start programs, which are in the same sandbox and end with it |
| `memory(bytes)` | A limit the system holds. The supervisor's own budgets need none |
| `socket(path)` | A local socket of the host's it may connect to. Nothing on Windows, where the pipe says so |
| `port(port)` | A port of this computer it may connect to, where the ports aren't its own |
| `device(path)` | One device, such as a tuner. Windows refuses it |
| `gpu(true)` | The graphics card, to encode and decode |

- **What is open in the host stays there.** A program gets its three standard handles and no other file.
- **The environment is the launch's alone**, but for the temporary folder and the home, which are always its own.
- **A path is what it really is.** On Linux and macOS each is resolved at the start, links and all, and `/` is refused.

## On Windows

A module's process runs in an AppContainer of its own, in a job, put round it from outside: there is no launcher, and the module does nothing for it. The host:

1. Makes a `Sandbox` for the module with the folders it may read and write. `prepare()` gives the AppContainer its permissions on them. That walks each folder, so it is done at install and when the folders change, not at each start. What it says of a folder replaces what was said before. A folder an administrator takes back needs `withdraw()`, with the module stopped, as a running program keeps the files it has open. `remove()` undoes all of it when the module is uninstalled.
2. Listens for the module with `contained::listen`, once for the Host API and once for its egress proxy (`Egress::serve`). Only that AppContainer and the host's own account can open those pipes, so each module has its own.
3. Gives the supervisor `Config::sandbox`. A process that has one is never started without it.

Four things about AppContainers decide the rest:

- **It can make a pipe only in a place of its own.** `WITTY_MODULE_SOCKET` is `\\.\pipe\LOCAL\<name>`, and the host opens the same pipe under the AppContainer's own path (`Sandbox::pipe`). No other AppContainer can open it.
- **It reaches no port of the host's, but does reach the ports of its own AppContainer.** So the supervisor starts a small bridge beside the process, in the same AppContainer and job. It listens on a port and passes each connection to the proxy's pipe. The process finds the bridge's port in the proxy variables, so every HTTP client works as it is. The bridge has no secret and no rights the module lacks, and passes on 64 connections at once, as many as the proxy takes. When it ends, the log says so and the process is started again with a new one. It is the host's own program, which calls `contained::bridge_if_asked()` first in its `main`, so the AppContainer must be allowed to read that file.
- **The job holds the number of programs:** the process, and the bridge if it has one. With `programs`, that limit is off, and what the process starts is in the same AppContainer and job. The limits for each program work as they do without the sandbox. The bridge counts as the module's own use: programs of one AppContainer can open each other, so a module could run code in its bridge.
- **`TEMP` and `LOCALAPPDATA` are its own,** in the AppContainer's folder, whatever the host sets.

A host that starts other programs itself holds `contained::starting()` while it does, on every system. While a sandboxed program starts, its standard handles can be inherited, and one of them carries the module's first token.

`Network::Open` gives the AppContainer the internet and the home network without the proxy, which holds no names. It is for a module with `network` for any host, or `network.listen.lan`. It never opens this computer's own ports.

**Where nobody is signed in**, as for a service, the host has no desktop that shows, and the system's window library, which many programs load without making a window, doesn't start without one. So the host makes a desktop for each room, which only that room's AppContainer may open. Where somebody is signed in, a room that is alone and doesn't draw gets one too, as the desktop that shows is closed to it. Other rooms use that one there.

**A module with `programs`** has a console without a window, which the programs it starts share.

Windows can't give a sandbox one device (`Sandbox::device`), so `prepare()` refuses that. An AppContainer may use the graphics card as it is.

**A room is a less privileged AppContainer.** What Windows opens to every AppContainer isn't open to it. The device behind all sockets refuses it, so it can make none: it can't connect, listen, send a packet, look up a name, or ask for this computer's name or network cards, with the system's library or round it. It has one capability, `registryRead`: it reads the settings that every program may read, and without it Windows loads no library that has a manifest. It may still read the files Windows itself gives such programs, as in `System32`.

A room with the graphics card (`gpu`) is an ordinary AppContainer, as the OpenGL drivers of graphics cards don't start in the other kind. It can make a socket and open a port of its own, and the firewall lets nothing in or out.

**Each start is checked.** A program starts stopped. The host asks Windows what it really may do: whether it is in an AppContainer, whether it lacks what every AppContainer has, and how many capabilities it holds. If that isn't what it should be, the program is ended before it did anything. `Sandbox::room` refuses where a layer is missing.

## On Linux

No launcher, no root and no setuid helper: the host makes everything ready, forks, and the new process puts the sandbox on itself with system calls before it becomes the module's program. In this order: the cgroup, namespaces, its file system, limits, no rights, Landlock, seccomp.

- **Namespaces.** A room has a user and a network namespace. Each program has its own for files, processes, IPC, the host's name and cgroups. It keeps the account it had, and no other account exists there.
- **Its file system is new and empty.** It holds what it was given, each at its own path; the C library, `libgcc_s` and `libstdc++`, file by file; public certificates and time zones, never a folder that also holds keys; `/dev/null`, `zero`, `full`, `random` and `urandom`; and a `/proc` with only its own processes. Everything else isn't there, and nothing but its own folders can be written. There is no `/tmp`: a program uses `TMPDIR`. With `Network::Open` it also has the system's files for looking up names.
- **Folders it may write are mounted `noexec`**, so nothing in them can be run or loaded as a library.
- **The first process of a process namespace is the module.** It inherits what its programs leave behind, and a `SIGTERM` it doesn't handle does nothing. The closed standard input is how a module hears that it should stop.
- **Its way out is a bridge**, as on Windows: the supervisor starts it beside the process, in the same network namespace, and it leads a loopback port to the proxy's Unix socket. Unlike on Windows, the module can't see or change its bridge.
- **System calls.** Those that aren't on the list don't exist for it (`ENOSYS`), which is how `clone3` and `io_uring` fall back to what a filter can check. Sockets are local, internet or route netlink. Without `programs` no call starts a process. Namespaces of its own it can't make, also not for its children. Of `prctl` it has only what is listed, so it can't undo that it ends with the host.
- **The graphics card needs the system's drivers.** With `gpu(true)` it gets the render nodes (never a screen), and may read and load every library in `/lib` and `/usr/lib`, as a driver may be any of them.
- **cgroups** are used only when the system hands one over: systemd's `Delegate=yes`, or a container with a writable one. The host then moves itself to a part of it called `witty-host`. It does so only when no other process is in its cgroup. Without one the host measures the room ten times a second and ends it when it is over; `memory_held()` says which it is. A room is always the first the system ends when the computer runs out of memory.
- **It ends with the host**, also when the host is killed.

**Without namespaces**, as with Docker's own rules or a system that keeps them from ordinary accounts (Ubuntu's AppArmor rule since 23.10), everything else still applies. The table says what is missing. Landlock adds up what each folder gives, so a folder it may only read, inside one it may write, can be written, and what it can write can be loaded as a library, though not run. Its temporary folder is a real one in the host's.

What helps a server there: a container started with a rule set that lets user namespaces be made, or a package that installs an AppArmor profile with `userns` for the server's program. Both are the administrator's choice, and neither is needed for the server to run.

## On macOS

The host writes a Seatbelt profile for each program and starts it through `/usr/bin/sandbox-exec`, which is part of macOS, puts the profile on itself with `sandbox_init` and becomes the program. `sandbox_init` can't be called between fork and exec, and a launcher of our own would do the same as Apple's. Both are called deprecated, and current browsers use the same interface. After the start the host asks the system whether the process is in a sandbox, and ends it if not.

- **What it has besides:** the system's own libraries and frameworks (every program is linked with them), time zones, certificates and what the hardware is. No other files, and none of the system's services: each sysctl, file and service in the profile is named.
- **No bridge.** Seatbelt can allow one port of this computer and nothing else, so it goes to the proxy's port itself. `own_ports()` is false.
- **Memory.** macOS has no limit for a group of programs, so the room is measured ten times a second and ended when it is over. It can be over for that long.
- **`programs`:** a program can leave its session and its parent, but not its sandbox. Each room's profile has a mark of its own, by which the host finds and ends what left.
- **`Network::Open`** is addresses, the system's name service and its certificate service. No local socket but those it is given.
- **It doesn't end by itself when the host is killed.** Its standard input closes, on which SDK modules stop.
- **`DYLD_` variables are dropped** by the system on the way through `sandbox-exec`.

## On both

- **A room has a folder of its own**, in the host's temporary folder: `TMPDIR`, `HOME` and the module's socket are in it. It is gone when the room is, unlike the AppContainer's folder on Windows, so what should last belongs in the data folder. The supervisor sets `WITTY_MODULE_SOCKET` to `m.sock` in it, and `Config::socket` isn't used.
- **The host's API socket** (`Config::host`) is given by the supervisor. No other sandbox reaches it, or any module's own socket, unless it is given it.
- **`prepare()` changes nothing.** It checks that the folders are there. `withdraw()` and `remove()` have nothing to undo: the next start has only what its `Sandbox` says.

## Rooms for a module's programs

`rooms` in `witty.json` lists programs the module has the host start in a sandbox of their own, narrower than the module's: see `startRoom` in the [Host API](reference/host-api.md). `witty_hostkit::rooms` is the host's side, used by the server and by `witty-host`:

- **What it has:** its own program, the package's `bundled/<platform>/`, what `read` names and the one folder of `write`. No network, no programs of its own, no host token, no bridge, and no variables but its folders. Without `jit` it can't make code: macOS and Windows hold that whole, and Linux refuses memory that is written and run at once.
- **What it is given is the very file that was checked.** The host opens each path one step at a time and follows no link, and gives the room that open file (`Sandbox::read_exactly`), so that nothing put in its place since then is given. A file of the data folder with a second name is refused. A native file's SHA-256 is checked again at each start, on a copy when the module could write it.
- **An item on Windows** is copied for the room, as Windows would have to write on the file who may read it. One over 1 GiB is given itself, and that is taken back when the room ends.
- **The channel** is a socket or pipe the host makes. The host carries what goes through it to the program's input and output. Nobody opening it within 10 seconds ends the room.
- **What it uses.** On every system the host looks at the room several times a second (`Sandbox::threads`, `Sandbox::processor`): it ends one with more threads than `threads`, and one that has had more processor time than `cpu` cores give in a minute, sooner the more it takes. These are limits on use and no wall: it can be over until the next look. A room the system can't measure is ended too. Behind that the system itself holds it to all the processor time its `seconds` could come to (`RLIMIT_CPU`; the Job object on Windows).
- **There is no exception.** Where a layer is missing, `getRoomSupport` says which and `startRoom` answers 501 (WM4066): an administrator's `Sandbox::without` is for modules only.

## A layer somebody agreed to do without

`Sandbox::without` names a layer an administrator agreed to do without. `waived()` lists those that are really missing, and the supervisor logs each at every start.

## The crate's own tests

`cargo test -p witty-sandbox` fails where a layer is missing. `WITTY_TEST_WITHOUT=1` runs the rest there.

## Not in the design

- IPC isolation on macOS, beyond what Seatbelt denies.
- A separate user per module.

## Modules that confine their own children

A module that starts children may confine them itself, as defence in depth. In a sandbox it can't make Linux namespaces for them, and on macOS it can't put on another profile, so it must go on when that fails. The SDK's `module-ci` workflow allows unprivileged user namespaces on Linux and sets `WITTY_REQUIRE_NAMESPACES=1`, so a test that needs namespaces fails, rather than skips, when they are refused.

## Ports on the home network

A module that reaches the home network (`network.listen.lan`, or `network` with `any`) may list the ports it binds, on the permission:

```json
{ "capability": "network.listen.lan", "why": "Streams games to the TV.",
  "ports": [ { "protocol": "udp", "from": 47998, "to": 48000, "why": "Video, audio and input." },
             { "protocol": "tcp", "from": 47984, "to": 47984, "why": "Control." } ] }
```

- Ports are 1024 to 65535, at most 4 ranges and 1024 ports in all, and a range's `from` is at most its `to`. `ports` is only for those two permissions. `witty check` says WM1018 for a range that can't be, WM2008 for `network` with only hosts, and the schema refuses it on any other capability.
- **The sandbox is to let the module bind exactly those ports** (designed, not yet enforced: see "Built and designed" above): UDP and TCP as listed, and no others, on the home network's addresses. A module that lists none can bind none. Linux: Landlock's port rules, for TCP from kernel 6.7 and for UDP from 7.2; macOS: Seatbelt `network-bind` rules; Windows: the `privateNetworkClientServer` capability plus the firewall rule the host makes for those ports.
- An administrator may move a range in the server's settings. The module reads the ports it was really given from `GET /v1/grants`: each grant of those two capabilities has `ports: [{ protocol, from, to }]`. A moved range keeps its length. `witty-host` answers with the declared ranges. In Rust, `grants.port("network.listen.lan", PortRangeProtocol::Udp)` gives the first granted port, and `grants.ports(…)` every range.
- A catalogue lists the ports of each version as `ports`, sorted and without repeats, so a store shows them at install with the permissions.

## Limits for each program

A process and what it starts share the process's `limits`. A program that needs far more than the process that starts it (a game, an encoder) has its own, by its name in `programs`:

```json
{ "capability": "programs", "why": "Runs games.", "programs": ["tool:ffmpeg", "game-runner"],
  "programLimits": { "game-runner": { "memory": "4GB", "cpu": 8, "reason": "Large games need it." } } }
```

- Each **run** (the program and everything it started) is measured by itself and held to these limits. It isn't counted in the limits of the process that started it, so an always-running process can say how little it needs.
- A run over its memory is ended, and nothing else: the process that started it goes on and sees its program end. The module's log says WM5012. A run over its `cpu` for a minute gets the lowest priority (WM5006).
- A program without `programLimits` counts as its process, as before. The sandbox is the same either way.
- `witty test` warns of a program that may hold more than 512 MB and gives no `reason`.

## Shared libraries the module lists

The high-risk capability `libraries` lists the shared libraries a process may load that are installed on the server's computer (`"libraries": ["libbluray"]`): the library's own name, with no extension and no path. A process asks `GET /v1/system-libraries/{name}` (`findLibrary`) and gets the absolute `path` to pass to its loader; it never builds a library path itself. A name that isn't listed in the granted permission is 403 with WM2003, and a listed library that isn't installed is 404 with WM4024.

The host searches only the system's library locations, for the versioned runtime file, and never takes a path from the module:

- Linux: `lib<name>.so.N`, from ldconfig's cache, then the standard library folders (`/lib`, `/usr/lib`, and their multiarch folders).
- macOS: `lib<name>.N.dylib` in the system and Homebrew library folders.
- Windows: `<name>-N.dll`, then `<name>.dll`, on the system's DLL search path.

The sandbox lets the process load only those libraries from the system's library folders (designed, not yet built). A process that is only useful with such a library says `optIn: "libraries"` (an optional permission), so the host never starts it when an administrator refuses it.

## Reading a file the scan sent: `readScanFile`

`GET /v1/scan/files` (`media.read`) gives a module the bytes of a file it was asked to identify. The server's side of it:

- **Check the path against what was sent.** The server keeps each `(library, path)` it sent to this module's `scanIdentify`, with the time, and serves a read only for an exact match sent in the last 10 minutes. Anything else is 404 with WM4001, the same answer for a library that doesn't exist, a path never sent, and one that has expired, so the answer tells a module nothing about the server's files.
- **Never touch the filesystem with a module-supplied path.** The library and path of the request are keys into that record, never joined to a folder or opened. The server opens the file it recorded itself (the library's folder and the path it sent), so `..`, absolute paths, links and drive names in the request can't reach anything.
- **Siblings.** A module may also read a plain file directly in the folder of a path that was sent (the data file a sheet names). The server resolves the folder from the sent path, never from the request, and takes only the file name from the module: a name that is empty, `.` or `..`, or has a `/` or `\\` in it, or a request whose folder isn't the sent path's folder, is 404. It opens no directory listing, so a module can't see what else is there, and refuses links: a symlink or junction that resolves outside the library is 404, the same answer as a missing file. A sibling is readable only while the sent file in that folder is within its 10 minutes. With no file of the exact name, the server takes the one file in that folder whose name differs only in ASCII case (a sheet made on another system names `FILM.BIN` for `film.bin`); when two do, neither, 404. The same rule finds the files a claim lists in `Identified.files`, and the item gets their real names. It finds the pictures a claim names in `Identified.artwork` the same way, by a name in the same folder: the server takes in each that is a PNG, JPEG or WebP of at most 2 MB as the item's picture of that kind, never one an administrator set by hand, and skips without an error a name that matches no file (or two) or a file it can't read. It hashes files itself, reading each file once for the hashes `scan.hashes` asks for and keeping them by path, size and modified time; the module never reads a file for that. It looks the name up itself, in that one folder, and the folder part of the request must match exactly.
- **Cap every call at 1 MiB.** A larger range is cut to 1 MiB (`Content-Range` says what was given); `Range` is required, so a call can't ask for a whole file; a start past the end is 416.

## Writing a file into a library: `putLibraryFile`

`PUT /v1/libraries/{id}/files/{path}` (`library.files.write`) is the one place a module's bytes reach a library's folder. The server's side of it:

- **Build the path itself.** Split `path` into names and refuse the request unless there are 1 to 8, each plain: not empty, `.` or `..`, no `/`, `\`, `:` or NUL, at most 255 bytes. Join them to the library's folder, which the server chose, never to anything from the request.
- **No links.** Make each folder on the way and open the file with create-new semantics, refusing a symlink or junction at every step (`O_NOFOLLOW`, or a check of each parent before and after); the real path of the parent must stay inside the library's folder. A file is never replaced, so there is no step that truncates or overwrites.
- **Which library.** Only a held library of this module with a folder, or one an administrator picked in a `format: library`, `x-witty-access: write` setting. Check this before any byte is read.
- **Limits first.** `Content-Length` is required and checked against `libraryFiles.maxBytes` (default 4 GiB, at most 64 GiB) and the volume's free space before the body is read, and the stream is cut at the length it said. A write that fails leaves no partial file.
- **Delete** removes only a file this module wrote, from the host's own record, never from a path the module names alone.
- **The scan, not the module, makes the item.** A module cannot make an item for a file by any other route.

## Reaching the internet: `network.internet`

The module's egress proxy resolves the name itself and connects to the address it resolved, so a name that changes between lookups cannot reach a private address. With `network.internet` it refuses loopback, private (10/8, 172.16/12, 192.168/16), link-local (169.254/16, fe80::/10), CGNAT (100.64/10), unique-local (fc00::/7), multicast, unspecified and IPv4-mapped forms of any of these, at every connection. A redirect is a new connection and is checked the same way.
## Reading an item directly: `media.read.direct`

The high-risk capability `media.read.direct` is for a process that says `helper: true` and nothing else. It lets a helper that links a native library, such as libbluray or libdvdnav, open an item where it is: `GET /v1/items/{id}/location` (`getItemLocation`) answers `{ "path" }`, the absolute path of the item's file, or of its folder for a disc, and the library opens it with its own calls. The server's side of it:

- **Only with the capability.** A call from a process that doesn't hold it, or that isn't a helper, is 403 with WM2003. The capability is opt-in: an administrator accepts it at install, and the host never starts the helper without it (`optIn`).
- **The grant is made at the process's start.** The sandbox gives that one process read-only access to the library folders, as folders and what is in them. It gives no write access, no access to anything else on the computer, and it doesn't let the process list a folder outside the library folders. The module's main process, and every other process, don't get it.
- **The path comes from the server.** The server finds the item's file or folder itself, from its own records, and answers its path. The request holds only the item's id, and the server checks the person or process may see that item as it does for `readItemFile`. An item the process may not open is 404, the same as one that isn't there.
- **Nothing is opened by the server.** It doesn't read the file for the helper, so the sandbox's grant is the only thing that decides what the helper can reach, and a path the module makes up leads nowhere that isn't already allowed.

## Native code the module downloads

A signed package covers everything that runs. A module that downloads native code, such as emulator cores, keeps that rule by listing what it may run:

- `native` in `witty.json` names a file in the package, `native.json` ([reference](reference/native.md)): a list of at most 4096 `{ name, sha256, os, arch, kind, size }`, `kind` being `library` or `program`. The module asks for the high-risk capability `native.run` (shown at install, with a reason), and `witty check` says WM1019 for a list that names a file twice or a capability with no list.
- The module downloads a file itself, through its network, **into its data folder**, and calls `POST /v1/native/verify { "file": "<path relative to the data folder>" }`. The host answers `{ "path" }`, in the module's native folder, only if the file's name, size and SHA-256 match an entry for the host's os and arch. Otherwise it answers 403 with WM4030 (not listed for this os and arch) or WM4031 (the size or hash differs) and deletes nothing. A path that leaves the data folder, is a link, or isn't a file is 400 with WM4032.
- The host hashes while it copies, so what was checked is what is kept, then moves the file (programs 0755, libraries 0644) and removes the download.
- `DELETE /v1/native/{name}` removes one.
- The folder's address is in the environment variable **`WITTY_NATIVE`**, set for a process that has `native.run`.

What the sandbox must hold to:

1. **Nothing in the data folder is ever executable or loadable as code.** No execute rights on it, no `mmap` with `PROT_EXEC` of its files, no `LoadLibrary` from it (macOS: Seatbelt refuses `file-map-executable` there; Linux: it is mounted `noexec`, and Landlock denies `execute`; Windows: not yet, as its permissions there still allow it).
2. **Only the native folder is read and execute for the module**, and it is not writable by the module: only the host writes it. A module without `native.run` has no native folder.
3. A program the module starts from it needs the `programs` capability as well, listing the path.

## Bundled native code and helpers

Native code can come with the module in two ways, and the sandbox treats them apart:

| | Bundled (`bundled`, `helper: true`) | Downloaded (`native.json`, `native.run`) |
| --- | --- | --- |
| Where it is | In the signed package, under `bundled/<os>-<arch>/` | Fetched by the module at run time, into its data folder, then moved to its native folder once its hash matches |
| What covers it | The package's signature, like every file | The signed `native.json` list, by name, size and SHA-256 |
| Who loads it | Only helper processes | Any process with `native.run` (programs also need `programs`) |
| Its folder | `WITTY_BUNDLED` | `WITTY_NATIVE` |
| Credited | `bundled` entries with `files` | `bundled` entries without `files` |

- **No system libraries.** A module never reaches a library installed on the server's computer:
  the host gives no system library folder and no way to find one. People install nothing.
- **Helpers alone load native code.** A helper is one of the module's processes, started with the
  same memory cap, limits and sandbox as any other. On Linux it is linked with the system's C
  library so it can load shared libraries, and `LD_LIBRARY_PATH` is its bundled folder alone. The
  module's other processes are static and reach a helper over a socket between its processes.
- **Its folder is read and execute, never write.** `bundled/<os>-<arch>/` is part of the installed
  package, which only the host writes.
- **The user library.** With the opt-in capability `native.userLibrary` (high risk, asked for as
  optional, consent: "A library you supply, at your own risk"), an administrator may set one
  library file in the setting that says `x-witty-user-library`. The host checks at each start of
  a helper that the path is absolute and names a regular file, and only then gives it as
  `WITTY_USER_LIBRARY`, to helpers granted the capability alone. The sandbox lets that one file
  be read and mapped executable, and nothing beside it.
- **Never packed:** a file whose path names `dvdcss`, `aacs` or `bdplus` (WM1041), whatever the
  folder, prefix or case. A library an administrator supplies is outside the package and isn't
  affected.
