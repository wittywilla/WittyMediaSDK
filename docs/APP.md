# Embedding a module in an app

`witty app` (plan §12) runs one module as an app on a person's own computer: WittyHost runs the module, and the
app's window shows its views. The pieces are in the SDK, so no module's app copies them:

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
- `storage`, kept per person and module in memory.

A request sent to another name than `options.host` is 421. WittyStudio uses the same parts, with its own guard:
`ViewHost::new(source, options)` gives `bridge()`, `open()` and `here(router)` to put together, where `source` (the
`witty_viewhost::Source` trait) says which host runs and where the views' files are at each request.

## Checking the module without its views

`witty_manifest::check_with(dir, CheckOptions { views: false, ui: None })` checks everything but the views' built
files: that each view's folder and page are there, and WM7001 (a page that loads from another address). What the
manifest says of its views (WM7002, WM1015, WM1016) is still checked. `check(dir, ui)` is `check_with` with the views
on.
