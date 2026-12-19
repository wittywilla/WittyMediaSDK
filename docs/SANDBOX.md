# What a host's sandbox does for ports and native code

This is for the people who write a host's sandbox (WittyMediaServer's `witty-sandbox`). `witty-host` does the host's half of what is below with no sandbox, so it can be tested.

## Built and designed

- **Built:** the egress proxy (`witty-hostkit`, `egress`). Each module has its own, on a port of this computer, with a secret. It refuses names that aren't in `network.hosts`, and a listed name that leads to this computer or the home network. It can't tell apart sites that share an address behind one name. Each connection shows in WittyStudio. It also takes connections from a listener it is handed (`Egress::serve`), such as a Unix socket or a named pipe.
- **Designed, not built:** the rest of the sandbox, in the `witty-sandbox` crate, which the server owns. Everything else in this file is the design.

## The OS sandbox, per system

A launcher limits itself and then becomes the module's program, so children inherit everything. The supervisor starts it in front of the module's command. One policy is compiled from the granted capabilities.

| | Linux | macOS | Windows | FreeBSD |
|---|---|---|---|---|
| Filesystem | Landlock (kernel 5.13+): read the package, read-write the data and runtime folders, read picked folders. Falls back to a mount namespace | Seatbelt profile generated per process (`sandbox_init` with a compiled profile) | AppContainer with ACLs on the package, data and runtime folders | None |
| Network | Network namespace with no interfaces unless `network`. With it, traffic goes through the egress proxy, which allows only the listed host names | Seatbelt denies `network*` except the host socket. With `network`, outbound only, through the proxy (`HTTPS_PROXY`), with a Seatbelt rule for the proxy's port | AppContainer without `internetClient` unless `network`. With it, the proxy | None |
| Child programs | seccomp allowlist; `execve` only with `programs` | Seatbelt `process-exec` only for listed programs | Job object: no child processes unless `programs` | None |
| Limits | cgroups v2 | rlimits and a watchdog | Job object limits | Resource limits only, for an ordinary account; a jail when run as root |
| Devices | Only the device nodes granted | IOKit rules for the granted classes | Device interface ACLs | None |

FreeBSD has no filesystem, network or program box, so it is one of the systems where a server refuses modules from other publishers ([SPEC section 22](SPEC.md#22-overrides)).

**Hostname allowlisting** can't be done by an OS sandbox, which sees addresses. The egress proxy is how `network.hosts` is enforced on every system, not only shown. SDKs set the proxy for their HTTP clients; the sandbox makes the proxy the only route out.

The plan, not yet tried: on Linux the module runs in an empty network namespace, where the launcher leads a loopback port to the proxy's Unix socket. On Windows the sandbox makes the pipe, open to the module's container, and the SDK's HTTP client uses it. The address is in `WITTY_EGRESS_SOCKET`, set only there; the secret stays in the proxy variables. Only macOS can allow the proxy's port and nothing else; Landlock on Linux allows a port on every computer, and an AppContainer on Windows reaches no port of its own computer.

Where a platform lacks a layer (Landlock on an old kernel), the host says so in its admin screens and in `witty doctor`, and treats `high`-risk modules as needing a second confirmation there.

## Not in the design

- IPC isolation. A module that needs it confines its own children (see below).
- A separate user per module.

## Modules that confine their own children

A module that starts children may confine them itself, for example with Linux user, network and IPC namespaces. Keep doing so, as defence in depth. The SDK's `module-ci` workflow allows unprivileged user namespaces on Linux and sets `WITTY_REQUIRE_NAMESPACES=1`, so a test that needs namespaces fails, rather than skips, when they are refused.

## Ports on the home network

A module that reaches the home network (`network.listen.lan`, or `network` with `any`) may list the ports it binds, on the permission:

```json
{ "capability": "network.listen.lan", "why": "Streams games to the TV.",
  "ports": [ { "protocol": "udp", "from": 47998, "to": 48000, "why": "Video, audio and input." },
             { "protocol": "tcp", "from": 47984, "to": 47984, "why": "Control." } ] }
```

- Ports are 1024 to 65535, at most 4 ranges and 1024 ports in all, and a range's `from` is at most its `to`. `ports` is only for those two permissions. `witty check` says WM1018 for a range that can't be, WM2008 for `network` with only hosts, and the schema refuses it on any other capability.
- **The sandbox is to let the module bind exactly those ports** (designed, not yet enforced: see "Built and designed" above): UDP and TCP as listed, and no others, on the home network's addresses. A module that lists none can bind none. Linux: Landlock's TCP port rules, and seccomp for UDP; macOS: Seatbelt `network-bind` rules; Windows: the `privateNetworkClientServer` capability plus the firewall rule the host makes for those ports.
- An administrator may move a range in the server's settings. The module reads the ports it was really given from `GET /v1/grants`: each grant of those two capabilities has `ports: [{ protocol, from, to }]`. A moved range keeps its length. `witty-host` answers with the declared ranges. In Rust, `grants.port("network.listen.lan", PortRangeProtocol::Udp)` gives the first granted port, and `grants.ports(…)` every range.
- A catalogue lists the ports of each version as `ports`, sorted and without repeats, so a store shows them at install with the permissions.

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
- **Siblings.** A module may also read a plain file directly in the folder of a path that was sent (the data file a sheet names). The server resolves the folder from the sent path, never from the request, and takes only the file name from the module: a name that is empty, `.` or `..`, or has a `/` or `\\` in it, or a request whose folder isn't the sent path's folder, is 404. It opens no directory listing, so a module can't see what else is there, and refuses links: a symlink or junction that resolves outside the library is 404, the same answer as a missing file. A sibling is readable only while the sent file in that folder is within its 10 minutes. With no file of the exact name, the server takes the one file in that folder whose name differs only in ASCII case (a sheet made on another system names `FILM.BIN` for `film.bin`); when two do, neither, 404. The same rule finds the files a claim lists in `Identified.files`, and the item gets their real names. It looks the name up itself, in that one folder, and the folder part of the request must match exactly.
- **Cap every call at 1 MiB.** A larger range is cut to 1 MiB (`Content-Range` says what was given); `Range` is required, so a call can't ask for a whole file; a start past the end is 416.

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

1. **Nothing in the data folder is ever executable or loadable as code.** No execute rights on it, no `mmap` with `PROT_EXEC` of its files, no `LoadLibrary` from it (macOS: Seatbelt refuses `file-map-executable` there; Linux: mount it `noexec` or deny `execute` in Landlock; Windows: no execute ACL).
2. **Only the native folder is read and execute for the module**, and it is not writable by the module: only the host writes it. A module without `native.run` has no native folder.
3. A program the module starts from it needs the `programs` capability as well, listing the path.
