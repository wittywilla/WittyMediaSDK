# WittyMediaSDK

The SDKs of [WittyMediaServer](https://github.com/wittywilla/WittyMediaServer), in Rust: one repository, one Cargo workspace. Each SDK builds on its own, and none depends on the server, on an app or on a module.

| SDK | What it is for | Where |
|---|---|---|
| **Modules** | Making a module: the `witty` crate, the `witty` tool, WittyStudio, the test host and the schemas of module API 7 | `crates/witty*`, [`schemas/7`](schemas/7), [docs/SPEC.md](docs/SPEC.md) |
| **Screens** | Pages described once and drawn the same by every app (SDUI 9) | `crates/witty-screens*`, [`schemas/sdui`](schemas/sdui), [docs/screens](docs/screens) |
| **App building blocks** | An app's window, scene, drawing, words, pages and web views | `crates/witty-{shell,scene,paint,text,page,webview*,visualizer,credits,mock-server}`, [docs/app](docs/app/README.md) |

WittyMediaServer's site is https://wittymediaserver.com.

## The module SDK

WittyMediaServer 0.10 takes module API 7. A module is a project of its own: `witty.json` says what it is and what it asks for, a program answers the server's calls, and its pages are screens every app draws the same way. The server reaches a module only through the contract in [`schemas/7`](schemas/7), and a module reaches the server only through the host API.

- **What a module can add:** [docs/EXTENSION-POINTS.md](docs/EXTENSION-POINTS.md), with the reference under [docs/reference](docs/reference).
- **Pages and views:** [docs/screens](docs/screens) for screens, [docs/VIEWS.md](docs/VIEWS.md) for a module's own web views.
- **What a module may do:** [docs/SANDBOX.md](docs/SANDBOX.md).
- **Releasing:** [docs/RELEASING.md](docs/RELEASING.md): CI, signed packages, withdrawing a version, catalogues.

### What it has

| Crate | What it is |
|---|---|
| `witty` | The runtime a module is built on: routes, jobs, events, page commands, sockets and the host API client |
| `witty-cli` | The `witty` tool |
| `witty-studio` | WittyStudio: a module running, with its pages, views and what it uses |
| `witty-host` | A host for tests: what a server does for a module, in one process |
| `witty-hostkit` | What a server and `witty-host` share: starting processes, their limits, sockets |
| `witty-manifest`, `witty-schemas`, `witty-doc` | Reading and checking `witty.json`, settings and routes |
| `witty-api` | The generated wire types and clients of the host and module APIs |
| `witty-gen` | The generator of those, from the schemas |
| `witty-screens` and its siblings | Screens (SDUI 9): the schema, the layout engine, the tools |
| `witty-engine` | What the tool does: new, check, test, pack, sign, catalogues |

The `witty` tool:

| Command | What it does |
|---|---|
| `witty new` | Makes a module from a template |
| `witty check` | Checks a module's files, listing every problem by file and field |
| `witty test` | Runs the module in a host and holds it to every call a server makes |
| `witty dev`, `witty studio` | Runs it with a test host, and with WittyStudio |
| `witty app` | Tries the module as an app has it, without a server, in your browser ([docs/APP.md](docs/APP.md)) |
| `witty pack`, `witty sign`, `witty keygen` | Builds and signs a package for each system, and makes a key |
| `witty bump`, `witty needs-bump`, `witty changelog` | Raises the version, fails when code changed without one, and prints a version's notes |
| `witty withdraw`, `witty restore` | Takes a version back, and undoes that |
| `witty catalog` | Works on a store's catalogue |
| `witty workflows` | Writes a module's CI and release workflows |
| `witty screens` | Checks, lints, edits, draws and tests screens |
| `witty build`, `witty verify`, `witty doctor`, `witty explain`, `witty schema` | Builds the programs, checks a signed package, checks the machine, explains an error code, prints a schema |

### How to get it

```bash
cargo install --locked --git https://github.com/wittywilla/WittyMediaSDK witty-cli
```

```bash
witty new hello -t service
```

A module depends on the `witty` crate, which `witty new` sets up.

## What it needs

Rust 1.100 or newer. Node.js for the view and Studio page tests.

On Linux, building the whole workspace also needs the development packages of the system's web view (GTK 3 and WebKitGTK 4.1) and of udev, for the [app building blocks](docs/app/README.md#linux-and-freebsd). The window, the graphics card and the fonts are opened when an app starts, so they need none. A module, the `witty` tool and the screens need none of it.

```bash
sudo apt-get install pkg-config libwebkit2gtk-4.1-dev libudev-dev
```

## Building and testing

```bash
cargo fmt --check
```

```bash
cargo clippy --workspace --all-targets --locked -- -D warnings
```

```bash
cargo test --workspace --locked
```

## Licence

GNU Affero General Public License v3.0 (or later): see [LICENSE](LICENSE) and [NOTICE](NOTICE). The app building blocks are GPL-3.0-only: each has a `LICENSE` of its own ([docs/app](docs/app/README.md#licences)). If you redistribute it or build on it, please keep the NOTICE attribution.

## Legal

WittyMediaSDK is an independent open-source project. It isn't associated with, sponsored by or
endorsed by any publisher, rights holder, service or other media software project. A module built
with it comes from whoever published that module. Any third-party names here only describe what it
works with, and belong to their owners. It's provided “as is”, with no warranty; see
[LICENSE](LICENSE). Local law applies to how you use it. This isn't legal advice.
