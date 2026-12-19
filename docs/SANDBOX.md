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
