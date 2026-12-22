# A module as an app of its own

Every module also works without a server: as an app on a person's own computer, over their own folders.

```bash
witty app                  # run this module as its app
witty app --browser        # the same, in your browser
witty pack --app           # make the app people download, for this system
```

A module does nothing for it. Its views, its screens (`screens.json`), its settings and its menu entries are the
app's, drawn by the renderer every WittyMediaServer app shares, so a page looks as it does everywhere else.

## What the app does

- **First run:** it asks for a folder for each library kind the module scans (`extends.scan.libraryKinds`). Folders
  are added and removed later under Settings. A module that scans nothing opens at once.
- **Menu:** the module's own entries, its libraries and the app's settings.
- **Settings:** drawn from the module's `settings.json`, both what each person sets and what an administrator does, as
  the one person of an app is both.
- **While it scans** it shows how far it is, and says in plain words when something goes wrong.
- **One at a time:** a second start gives its files to the app that runs, and brings that to the front.
- **Its own files** are in `%APPDATA%\<name>` on Windows, `~/Library/Application Support/<name>` on macOS and
  `$XDG_DATA_HOME/<identifier>` (`~/.local/share/<identifier>`) on Linux. `--data <folder>` or `WITTY_APP_DATA` names
  another. `witty app` uses the same folder as the installed app, so give it `--data` to keep the two apart.
- **The window** is the system's own web view: WebView2 on Windows, WKWebView on macOS and WebKitGTK on Linux. Where
  there is none, or no screen, the app opens in the person's browser, and stops a minute after its last page is closed.
- **Only this computer** reaches it. Its page is on a loopback address at a free port; the address that opens it works
  once, for ten minutes, and leaves a cookie no script can read. A call from another origin is refused, and so is a
  request sent to another name.

## What needs a server

An app has one person and one computer. What a module asks for beyond that isn't pretended: the app lists it under
Settings, About, with the reason, and a page that needs it says so in place of an empty screen. That is, for one,
other people and their limits, other modules' services, signing in from other devices and remote access. A module can
make these permissions `optional` and do without.

## Adding things for the app: `app.json`

An optional file in the module's folder. A server never reads it.

```json
{
  "name": "Photos",
  "identifier": "org.example.photos",
  "icon": "app-icon.png",
  "files": [{ "name": "Photo", "extensions": ["jpg", "png"], "types": ["image/jpeg", "image/png"] }],
  "arguments": [
    { "name": "album", "help": "Opens an album", "to": "/page/photos-album?album={value}" },
    { "name": "map", "help": "Opens the map", "to": "/view/map" }
  ]
}
```

| Field | What it is | Without it |
|---|---|---|
| `name` | The app's name | the module's |
| `identifier` | The name the system knows it by | `app.witty.<module id>` |
| `icon` | A square PNG of at least 256 pixels, best 1024 | the manifest's `icon`, when it is a PNG |
| `files` | Files the app opens. The system offers the app for them, and one that is opened goes to the module's player, reader or page for its kind | none |
| `arguments` | Arguments on its command line, each for a place in the app: `/page/<page>` or `/view/<view>`. One with `{value}` in `to` takes a value: `--album summer` | none |

Every app has `--data <folder>`, `--browser`, `--module <folder>`, `--install`, `--uninstall`, `--help` and
`--version`, and takes files to open, so those names are taken.

## Packing it

`witty pack --app` makes one archive for each platform in `dist/`: a `.zip` for Windows, a `.zip` with the `.app` for
macOS and a `.tar.gz` for Linux. `--platform`, `--all`, `--out` and `--channel` work as they do for a package. Build
each system's app on that system, as with a package.

| In it | What it is |
|---|---|
| the program | made for this app around the `witty-app` crate, with its name and icon |
| `module/` | the module, as `witty pack` packs it, and `app.json` |
| `tools/` | the programs the module's `tool:` permissions name, which on a server the server brings |
| `CREDITS.md`, `credits.json` | whose work the program holds; the module has its own |

- **Tools.** Put them in the module's `tools/<platform>/` (`tools/linux-x64/ffmpeg`), with the licences they need, or
  name the folder with `--tools`. A tool that isn't there stops the packing, unless the permission is `optional`.
- **Nobody installs anything.** On Linux the program people start needs nothing of the system. It starts the one in
  `window/` when the system has WebKitGTK 4.1, and opens the browser when it hasn't. Building the Linux app needs
  `libwebkit2gtk-4.1-dev` and both Rust targets (musl and gnu).
- **Menu and file types.** A macOS app has them as it is. On Windows and Linux the app adds itself to the person's
  menu, and to the programs offered for its files, from Settings or with `--install`; `--uninstall` takes that back.
- **It isn't signed**, and no key is asked for. Windows and macOS warn about an unsigned app that was downloaded: sign
  it with your own certificate, and on macOS have it notarized, before you publish it.

## Using the crates

The rest of this page is for an app that embeds a module in a page of its own. `witty_app::run` is the whole app;
under it are:

- **`witty-host`** runs the module and answers the whole Host API, with the person's own folders as its libraries
  and the people the app says;
- **`witty-viewhost`** serves the module's views, answers what they ask of the host, and makes the addresses they
  open;
- **`witty_manifest::check_with`** checks the module without its built views, for an app that builds them later.

## Folder libraries

```rust
let o = witty_host::Options::new(&dir, manifest, routes, commands)
    .folder_library("Games", "games", Path::new("/home/pat/Games"))
    .owner_only("Pat");
let host = witty_host::WittyHost::start(o)?;
```

- `Options::folder_library(name, kind, path)` adds a library of a folder. `kind` is a **library** kind the module
  scans (`extends.scan.libraryKinds`); its items have the **item** kinds the module's identify hook says
  (`Identified.kind`), so a `games` library holds `game` items. Without one, an item has the module's one declared
  media kind, or the library's kind. A kind the module doesn't scan, or a path that isn't a folder, is refused.
- A host with a folder library has none of the made-up libraries and items; a host without one keeps them, for tests.
- **The scan** walks the folder (hidden files and folders are left out, and a link to a folder isn't followed), sends
  the files whose names end as `extends.scan.extensions` says to the module's identify hook (`scanIdentifyBatch` a
  folder at a time with `batch`, with the `hashes` it asks for, which are kept by path, size and modified time), and
  makes the items: files with one `group` are one item, and the files a claim lists (`Identified.files`) belong to its
  item, after it. The module may read every file of the folder with `readScanFile`, as on a server. Items that are new
  or changed are described with the describe hook (`describe`): its `title` and `year` replace the identified ones,
  and its `fields` are the item's, as `<module id>.<name>`. An item's id is the same for the same file every time.
- **Events:** `library.scan.started`, `library.scan.progress` (at most once a second) and `library.scan.finished`
  (with `added`, `changed` and `removed`), and `library.item.added`, `changed` and `removed` for each item.
- **Watching:** the folder is watched (the `notify` crate), and scanned again once it has been quiet for 2 seconds
  after a change (`Options::rescan_after` changes it, which tests shorten). `WittyHost::rescan(id)` scans it now, and
  `rescanLibrary` from the module does too.
- **While it runs:** `WittyHost::add_folder_library(name, kind, path)` adds one and scans it before it returns;
  `WittyHost::remove_library(id)` removes it and stops watching it.
- **Files:** `readItemFile` streams an item's file from the disk, a piece at a time, with `Range` (one range: `a-b`,
  `a-` or `-n`; a range past the end is 416). The file is never read whole into memory.

## People

- `Options::people(list)` gives the people the host has, as they are, in place of the made-up three.
- `Options::owner_only(name)` gives one: an administrator with no limits, the owner of the computer.

## The view host

```rust
let opts = witty_viewhost::Options { host: "127.0.0.1:8123".into(), key: witty_hostkit::secret() };
let app = witty_viewhost::router(host.clone(), opts).merge(my_own_page);
```

`witty_viewhost::router(host, options)` is an axum `Router` with everything a view needs, at `options.host`:

- **the bridge**, `POST /api/call`, `/api/call/raw`, `/api/view/settings`, `/api/view/storage`, `/api/image`,
  `/api/socket`, `/api/media`, `/api/reader/open` and `/api/reader`, which the app's page posts its views' calls to
  (they arrive by `postMessage`), for a person of the host. Only the app's own page may call it: a call whose
  `Origin` isn't `http://<host>` is 401;
- **a view's files**, `/view/<key>/<view>/<file>`, with the policy that keeps the view in its sandbox (its own files,
  the host kit's scripts at `/api/kit/`, the host's pictures and media, the image hosts its manifest lists, the
  module's sockets, and for a reader view the readers' addresses);
- **the addresses the bridge makes**, each with a signed ticket for it alone: pictures, motion clips, media, sockets
  and a reader's book;
- `storage`, kept per person and module: in memory with `ViewHost::new`, or in a file with `ViewHost::kept`.

A request sent to another name than `options.host` is 421. WittyStudio uses the same parts, with its own guard:
`ViewHost::new(source, options)` gives `bridge()`, `open()` and `here(router)` to put together, where `source` (the
`witty_viewhost::Source` trait) says which host runs and where the views' files are at each request.

## Checking the module without its views

`witty_manifest::check_with(dir, CheckOptions { views: false, ui: None })` checks everything but the views' built
files: that each view's folder and page are there, and WM7001 (a page that loads from another address). What the
manifest says of its views (WM7002, WM1015, WM1016) is still checked. `check(dir, ui)` is `check_with` with the views
on.
