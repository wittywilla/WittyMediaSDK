# What a host's sandbox does for ports and native code

This is for the people who write a host's sandbox (WittyMediaServer's `witty-sandbox`). `witty-host` does the host's half of what is below with no sandbox, so it can be tested.

## Ports on the home network

A module that reaches the home network (`network.listen.lan`, or `network` with `any`) may list the ports it binds, on the permission:

```json
{ "capability": "network.listen.lan", "why": "Streams games to the TV.",
  "ports": [ { "protocol": "udp", "from": 47998, "to": 48000, "why": "Video, audio and input." },
             { "protocol": "tcp", "from": 47984, "to": 47984, "why": "Control." } ] }
```

- Ports are 1024 to 65535, at most 4 ranges and 1024 ports in all, and a range's `from` is at most its `to`. `ports` is only for those two permissions. `witty check` says WM1018 for a range that can't be, WM2008 for `network` with only hosts, and the schema refuses it on any other capability.
- **The sandbox lets the module bind exactly those ports** (UDP and TCP as listed) and no others, on the home network's addresses. A module that lists none can bind none. Linux: Landlock's TCP port rules, and seccomp for UDP; macOS: Seatbelt `network-bind` rules; Windows: the `privateNetworkClientServer` capability plus the firewall rule the host makes for those ports.
- An administrator may move a range in the server's settings. The module reads the ports it was really given from `GET /v1/grants`: each grant of those two capabilities has `ports: [{ protocol, from, to }]`. A moved range keeps its length. `witty-host` answers with the declared ranges.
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
