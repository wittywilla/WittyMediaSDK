# Extension points and shared features (module API 7)

Module API 7 opens WittyMediaServer to every module in the same way. This project's modules and
anyone else's use the same manifest and the same public packages. No module gets a private hook, a
special case or a code path of its own in the server. A module adds to the host only through
the **extension points** below. It offers features to other modules, and uses theirs, only through
the host's **shared-feature registry**.

A module needs nothing from a server except what it names:

- `minServer` and `maxServer` in `module.json`;
- a range for every host feature it uses, in `integration.json`'s `host`.

A server that offers less refuses the module and says why. An app too old to draw an extension
point hides it and never breaks.

Start a new module with `witty new <folder>` (`-t service` for one with a program, `-t view` for
one that is only pages). `witty check` and `witty test` then hold it to every check a server makes
and every call a server makes.

## Contents

- [What a module declares, and where](#what-a-module-declares-and-where)
- [Host features and their ranges](#host-features-and-their-ranges)
- [Running something: `run`](#running-something-run)
- [Menus and menu items](#menus-and-menu-items)
- [Navigation and pages](#navigation-and-pages)
- [Page commands](#page-commands)
- [Settings sections](#settings-sections)
- [Item actions](#item-actions)
- [Home rows](#home-rows)
- [Player controls](#player-controls)
- [Background jobs](#background-jobs)
- [Scans](#scans)
- [Tasks](#tasks)
- [Diagnose](#diagnose)
- [Uploads](#uploads)
- [Backup, restore, export and removal](#backup-restore-export-and-removal)
- [Why a module can't do something now](#why-a-module-cant-do-something-now)
- [Containers](#containers)
- [API routes](#api-routes)
- [Bundled native code](#bundled-native-code)
- [Shared features](#shared-features)
- [How every app draws them](#how-every-app-draws-them)
- [Rules every extension point follows](#rules-every-extension-point-follows)

## What a module declares, and where

| Extension point | Declared in | Drawn or run by |
|---|---|---|
| The main menu | `sdui.json` `navigation` | Every app's own menu |
| Other menus: account, Add, admin | `integration.json` `extends.menus` | Every app, from `GET /api/v2/extensions` |
| Pages | `sdui.json` `pages` | Every app (server-driven) |
| Web screens of its own | `integration.json` `web.routes` | The web app and the desktop app only |
| Settings sections | `sdui.json` `settings` | Every app's own Settings |
| A web screen in Settings | `integration.json` `web.settings` | The web app |
| Item actions and library actions | `integration.json` `extends.actions` | Every app's item and library menus |
| Home rows | `sdui.json` `sources` with `"home": true`, or `inserts` with `"page": "home"` for a place of its own | Every app's Home |
| Player controls | `integration.json` `extends.playerControls` | Every app's player |
| Background jobs | `integration.json` `extends.jobs` | The server's job runner, shown in Tasks |
| API routes | `integration.json` `http` | The server's route proxy |
| Shared features | `integration.json` `provides` and `uses` | The host's registry |

`sdui.json` and the parts of `integration.json` not listed here (`web.cards`, `players`, `readers`,
`setup`, `scan`, `live`, `data`, `lifecycle`, `network`) are described in WittyMediaServer's
`docs/SDUI-MODULES.md` and `docs/MODULES-API5.md`.

## Host features and their ranges

`integration.json` is format version 2. Its `host` object names a range for **every** host feature
the module uses. `wittymodule check` and the server both refuse a file that uses one without
naming it.

| Host feature | Needed when the module has | WittyMediaServer 0.9.5-alpha offers |
|---|---|---|
| `http` | `http` routes | 1 |
| `web` | a web part | 6 |
| `sdui` | (its `sdui.json` names its catalogue revision instead) | 8 |
| `host` | a service (`delivery: helper`), which calls the host API | 3 |
| `ext` | anything in `extends` | 1 |
| `features` | `provides` or `uses` | 1 |

A range is one or two comparisons: `">=1 <2"`, `">=3"`, `"1"`. Write the version you tested
against as the lower bound and the next major as the upper bound.

## Running something: `run`

A menu entry, an action and a player control all say what happens when someone chooses them. They
use a `run` with **exactly one** of these:

| Field | What happens |
|---|---|
| `op` | One of the module's SDUI ops (`sdui.ops`). The server calls the op's route for the person who chose it. Where there is an item, the item's id fills the route's item parameter, and the server checks the person may see that item first. |
| `route` | A place in the app, such as `/page/wittyhello` or `/item/{id}/credits`. `{id}` is the item's id. |
| `page` | One of the module's own SDUI pages, by id (`<module>` or `<module>-…`). Every app can open it. |

Prefer `op` or `page`. A native app can draw both, while a `route` it doesn't know is hidden.

## Menus and menu items

The **main menu** is `sdui.json`'s `navigation` (see `docs/SDUI-MODULES.md`, Navigation). Every
other host menu is `extends.menus`:

```json
"extends": { "menus": [
  { "id": "wittyhello-tidy", "menu": "admin", "label": "Tidy notes", "icon": "sparkles", "admin": true, "run": { "op": "wittyhello.tidy" } },
  { "id": "wittyhello-mine", "menu": "account", "label": "My notes", "icon": "list", "run": { "page": "wittyhello" } }
] }
```

| Field | Required | What it is |
|---|---|---|
| `id` | yes | `<module>` or `<module>-…`, unique among the module's menu entries |
| `menu` | yes | `account` (the person's own menu), `add` (the Add menu) or `admin` (the administrator's tools) |
| `label` | yes | One line of plain text, at most 40 characters |
| `icon` | no | One of the host's icons (the SDUI catalogue's `Icons`), so every app draws the same picture |
| `admin` | for `admin` | Shown to administrators only |
| `run` | yes | [What happens](#running-something-run) |

Entries go after the host's own entries, in order of module id and then file order.

## Navigation and pages

- **Pages** are `sdui.json` `pages`. Every app draws them, TVs included.
- **A web screen of the module's own** is `integration.json` `web.routes`, drawn by the module's web
  bundle. A TV app never shows it. Anything a person needs on a TV also needs an SDUI page.

## Page commands

An app posts every command of a page to the server: `POST /api/v2/commands/{op}` with
`{screen, section?, item?, params?}`. A module's command is `<module>:<name>` (`wittyplay:room.create`): the colon
tells it from the server's own commands, which are bare and may hold dots (`library.rescan`). It is
declared in its screens.json `commands` with no `call` and no `path` (one with `call` goes to that route
instead), and `witty check` refuses a module's command without its `<module>:` prefix. The server strips
`<module>:` and calls the module's Module API operation `uiCommand`, `POST /v1/ui/commands/{command}`
(since 7.0), like `uiSource` does for a source. In Rust a module registers one with
`Module::command("name", handler)`, whose handler answers `Result<Answer, Problem>`, and the host calls
`WittyHost::command(person, name, &request)`, which answers the typed `Answer`:

```rust
Module::new().command("rename", |_cx, req: CommandRequest| async move {
    Ok(Answer::refresh().with_message("Renamed", "success"))
})
```

- The request is `CommandRequest`: `screen` (the page's id), `section`, `item` (exactly as the app
  sent it) and `params` (the action's params).
- The answer is the SDUI Answer (wire version 9): what the app shows, sets, replaces, refreshes, opens
  or closes. Its fields are `errors`, `set`, `replace`, `refresh`, `go`, `close`, `message` and `tone`.
  `Answer::refresh()` (`{"refresh": true}`) says there is nothing more; `Answer::errors([("name", "is taken")])` keeps a form open.
- A form with wrong fields answers 200 with `errors`, a field name to a message, which keeps the form
  open. A Problem is only for a failure.
- A command the module doesn't have is 404 WM4001, and the app gets that 404.

## Settings sections

- **Every app:** `sdui.json` `settings`. The module describes its settings, and each app draws them
  with its own controls under Settings → Modules → the module. A `slot` places a page in one of
  Settings' own places instead.
- **The web app only:** `integration.json` `web.settings`, for a richer section the module's bundle
  draws. Describe the same settings in `sdui.json` too, so native apps aren't left without them.

## Item actions

```json
"extends": { "actions": [
  { "id": "wittyhello-note", "on": "item", "label": "Add a note", "icon": "list", "run": { "op": "wittyhello.note.add" } },
  { "id": "wittyhello-all", "on": "library", "label": "Notes in this library", "icon": "list", "run": { "route": "/page/wittyhello" } }
] }
```

| Field | Required | What it is |
|---|---|---|
| `id` | yes | `<module>` or `<module>-…` |
| `on` | yes | `item`: a title's menu, its page and its card's long press. `library`: a library's menu |
| `label`, `icon` | label | As for menus |
| `mediaKinds` | no | Only items of these kinds (`movie`, `episode`, `game`, …). For `item` actions only |
| `libraryKinds` | no | Only items in, or libraries of, these kinds |
| `admin` | no | Administrators only |
| `confirm` | no | A question, at most 200 characters, asked before the action runs. Use it for something that can't be undone |
| `run` | yes | [What happens](#running-something-run) |

The server hides an action from a profile kept from the module's `feature`. It runs an `op` only
after checking the item, exactly as for the module's own route.

An action that runs a view (`"run": { "view": "<name>" }`) opens that view with `params` in its `hello`
answer: `{ "item": "<item id>" }` for `on: "item"`, and `{ "library": "<library id>" }` for
`on: "library"` (`witty.params.item`, `witty.params.library`). The view checks only what it was
given: the calls it makes are the person's own, as for any view. See [VIEWS.md](VIEWS.md).

## Home rows

A source with `"home": true` has a row on Home, titled with the source's `title`, where the page has its
modules' rows:

```json
"sources": [ { "type": "wittyhello.recent", "label": "Said lately", "title": "Said lately", "yields": ["view"], "cardStyle": "tile", "home": true } ]
```

It is asked without parameters, so none may be required, and it is left out for anyone the module isn't for.
A row that needs another component or a place of its own is an **insert** into the built-in page `home`. Use
one or the other for a source, or its row is there twice:

```json
"inserts": [ { "page": "home", "after": "continue", "section": { "id": "wittyhello-home", "component": "Shelf", "source": { "type": "wittyhello.recent" } } } ]
```

An insert is an ordinary section afterwards. A profile can move it or hide it, and an administrator who
replaced Home with their own page doesn't get it (`docs/SDUI-MODULES.md`, Inserts).

## Player controls

```json
"extends": { "playerControls": [
  { "id": "wittyhello-bookmark", "label": "Bookmark this moment", "icon": "star", "place": "bar", "mediaKinds": ["movie", "episode"], "run": { "op": "wittyhello.bookmark" } }
] }
```

| Field | Required | What it is |
|---|---|---|
| `id`, `label`, `icon` | id, label | As for actions. A control on the `bar` needs an icon: it is drawn as one, with the label as its accessible name and tooltip |
| `place` | yes | `bar`: the player's own row of buttons. `menu`: the player's menu, or the remote's menu button |
| `mediaKinds` | no | Only while playing these kinds |
| `admin` | no | Administrators only |
| `run` | yes | An `op` or a `page`, never a `route`: a control doesn't leave the player. An op's request carries `{"at": seconds}` |

## Background jobs

```json
"extends": { "jobs": [ { "id": "wittyhello-tidy", "label": "Tidy notes on removed titles", "every": "24h", "atStart": true, "time": "10m" } ] }
```

| Field | Required | What it is |
|---|---|---|
| `id`, `label` | yes | The label is shown in Tasks, at most 60 characters |
| `every` | no | How often it runs, from `1m` to `168h`. Left out, it runs only at start or when an administrator runs it from Tasks |
| `atStart` | no | Run once soon after the server starts or the module is turned on |
| `after` | no | Wait this long after the module starts, then run: `1ms` to `24h`. With `every`, it goes on at that interval from then; without, it runs once |
| `time` | no | The longest a run may take before the server stops it: `1s` to `24h`, `1h` when left out |

The server's job runner owns the schedule:

- It calls the module's service with `job.run` (`wittymodule.CallJobRun`), giving `JobArgs`: the id,
  and why it runs (`schedule`, `start` or `admin`).
- It never runs two of one job at once, and doesn't run jobs while the module is off.
- It shows each run in Tasks.
- A job reports its progress through the host API's `Task`. An error it returns is shown in Tasks.

In Rust, answer a job with `Module::job(id, |cx, run| async { ... })`.

### Resting while people watch

A long background check (a crawl, a damage scan of a disc library) should not take the drive or the
processor from playback. Read `getActivity` (`GET /v1/activity`, no capability) once at start: it
answers `{playing}`, the number of active play sessions on the server. Then subscribe to the event
`activity.changed` (`"events": {"subscribe": ["activity.changed"]}`, also no capability), whose data
is `{playing}` too. The host sends it only when the count goes from 0 to more than 0 or from more than
0 to 0, so a module that rests while `playing > 0` and carries on at 0 costs nothing when idle. It
says how many, never who or what. In `witty-host`, `Options::playing(n)` sets the starting count and
`WittyHost::set_playing(n)` changes it; the host counts only what a test sets, not its own sessions.

## Scans

A library scan is the server walking a library's folder, asking the module that scans that kind which files are its
own (`scanIdentify`) and making items. A module can follow a scan, ask how it is going, cancel one, take a folder's
files at once, ask for their hashes and name the pictures that go with a file.

### What an item is: `kind` and `moduleKind`

`Item.kind` is one of the host's own closed list, or one the module declares in `declares.mediaKinds`: apps choose by it how to show and play an item. The module's **own word** goes in `moduleKind` (`Identified.moduleKind`, `LibraryEntry.moduleKind`; a small letter, then letters, digits and `-`), such as `cd`. The host keeps it on the item beside `Item.module`, the module whose item it is. `listItems` and `listFacets` filter on `module` and `moduleKind`, and `listFacets` counts by either. Two modules may use one word for two things, so filter on both.

`listItems` with `ids` (at most 500) and `detail=true` gives the collections and the intro and credits markers of a page of items in one call. `ItemDetail.collections` and `ItemShow.collections` list only the collections the item or show is a **direct member** of. A collection that is private to a person is there only when the call acts for that person: never for anyone else, administrators included, nor for the module itself.

An item that a person may not see, by library or by age limit, is left out of `listItems` and `listFacets`, and is a 404 everywhere else, on a call that acts for that person.

### The order of a scan's calls

The host asks `scanIdentify` (or `scanIdentifyBatch`) for the files, makes the items, and then **always** asks `scanDescribe` for each item that is new or whose files changed, when `extends.scan.describe` is set: once an item, not once a file, and before `library.item.added` or `library.item.changed` tells of it. When it fails, the item stays as identified and the next scan asks again.

A `year` of **0 means none**, in `scanDescribe`'s answer and in `updateItem`: the year the item had is taken away. Leave `year` out to keep it. An item's own `year` is never 0: it is left out.

`getLibraryScan` and `library.scan.progress` say `done` (files looked at), `found` (those that became items, never more than `done`) and, once the host has counted them, `total`. Without `total`, show how many are done and no share.

### Hearing a scan: `scans.read`

The capability `scans.read` (medium risk) lets a module subscribe to two events, besides `library.scan.finished`
(which needs none). `witty check` says WM2002 for a subscription without it.

| Event | Data | When |
|---|---|---|
| `library.scan.started` | `{library, scan}` | A scan of a library started. `scan` is its id. |
| `library.scan.progress` | `{library, scan, done, found}` | The scan has looked at `done` files and taken in `found` of them as items. At most once a second for each scan. |
| `library.scan.finished` | `{library, scan?, added?, changed?, removed?}` | The scan ended, or was cancelled. `scan` is the id the other two gave. |

### Asking, and cancelling: `getLibraryScan` and `cancelLibraryScan`

- `GET /v1/libraries/{id}/scan` (capability `library.read`) answers `{running, scan?, done, found, startedAt?}`. With no
  scan running, `running` is false, `done` and `found` are 0 and `scan` and `startedAt` are left out. An unknown
  library is 404 with WM4001.
- `DELETE /v1/libraries/{id}/scan` (capability `library.write`) cancels the running scan, and is 204. It is for a
  library this module holds or created only: any other is 403 with WM4009. A library with no scan running is 404
  with WM4001. The scan stops at its next file, keeps what it added, and ends with `library.scan.finished`.

### A folder at a time: `scan.batch`

A module that identifies many small files (a game library) pays for each `scanIdentify` call. With
`"extends": {"scan": {"identify": true, "batch": true}}` the host sends `POST /v1/scan/identify-batch`
(`scanIdentifyBatch`) once for each folder, **in place of** `scanIdentify`, with `{library, kind, folder, files}`:
1 to 512 `Identify` (a larger folder comes in several calls). The module answers `{results}`, one `Identified` for each
file, in the same order and as many. Any other count is a WM3002 from the host, and none of that call's files is taken
in. `batch` needs `identify` (WM1034). In Rust, answer it with `Module::scan_identify_batch`; a module that says `batch`
needs no `Module::identify`.

### Hashes: `scan.hashes`

`"hashes": ["crc32", "md5", "sha1"]` (one to three of them, each once; they need `identify`, WM1035) makes the host send
`Identify.hashes` with `{crc32?, md5?, sha1?}` of the whole file in lower case hex, only for the files sent to this
module and only the ones asked for. The host reads a file once and keeps the hashes by its path, size and modified
time, so a file that hasn't changed isn't read again. A module that looks files up in a catalogue by hash asks for
the one that catalogue uses.

### Pictures from a claim: `Identified.artwork`

`Identified.artwork` is `{poster?, backdrop?, logo?, thumbnail?}`, each the name of a sibling file in the same
folder, found as `readScanFile` finds one (the exact name, then the one file that differs only in ASCII case). The host
takes each in as the item's picture of that kind when it makes the item. A picture an administrator set by hand wins,
and a name with no file (or two), or a file that can't be read or isn't a PNG, JPEG or WebP of at most 2 MB, is skipped
without an error.

### Library `.nfo` files: `Library.readNfo`

Every `Library` says `readNfo`: whether an administrator turned on reading the `.nfo` file beside each item for that
library. It is false until they do.

### In `witty-host`

- `h.scan_started(library)`, `h.scan_progress(library, done, found)` and `h.scan_finished(library)` run a scan the
  way the server does: they send the three events (progress at most once a second by the host's clock, which
  `h.advance` moves) and `getLibraryScan` follows them. Each gives a problem for a library that isn't there or has no scan
  running.
- `h.scan_identify` sends the files with the manifest's `batch` and `hashes`, refuses an answer of the wrong length, and
  records the pictures a result names: `h.artwork()`.

## Opening another app: `launches`

A module whose person needs another app on their device, such as a player of its own kind of stream, lists it in
`witty.json` and offers a `launch` action:

```json
"launches": [ { "android": "com.example.player", "why": "Plays the stream from your own computer" } ]
```

```json
{ "type": "launch", "url": "https://example.org/store-page",
  "params": { "android": { "package": "com.example.player", "activity": ".Start", "extras": { "host": "10.0.0.2" } } } }
```

- An administrator is shown each entry with its `why`, at most 8.
- A host takes out every `launch` of a package that isn't listed, and every one that isn't sound, before an app sees
  it, with the button or row that only did that. `witty check` says `WM1098` for one written in a screens file.
- `extras` are at most 16, each a text of at most 1 KB, a number, or yes or no. A text that begins `file:` or
  `content:` is refused: an app is never handed a file of the device's or another app's content.
- `url` is `https` only: the store's page, opened when the app isn't installed.
- **The app says which app opens** before it leaves.
- **Android and Android TV only.** Elsewhere the action is left out of the page. There is no `params.desktop`: a
  desktop app can't be started this way.

## People

Every call that acts for a person carries them in `Witty-Context` (`Cx::person()`):

- **`id`** is a string of 1 to 128 characters: the server's profile id, the same as `hello.person.id` of a view. Every
  place that names a person (`person` and `watchedBy` of the Host API, `AuditEntry.person`, the `user` of
  `user.deleted` and `playback.*`, the `userId` of the statistics) takes and gives that string.
- **`maxAge`** (optional) is the profile's age ceiling in years: the oldest rating it may see. It is left out when the
  profile has none.
- **`kindsOff`** (always there, may be empty) lists the kinds `game`, `video`, `music` and `read` the profile may not
  use. `limited` is true when `maxAge` is there, `kindsOff` isn't empty, or a parental feature is off.

`getSettings` says which keys were really set: `set` lists the keys an administrator set, and `personSet` (only with a
person on the call) the keys that person set themselves. A key in neither only has its default (`Settings::is_set(key)`
asks). `witty-host` keeps these: a key is in `set` once `putSettings` or `h.set_settings` changed it, and in
`personSet` once `putMySettings` did and until the person puts the default back with null.

`witty test` runs a module as three people, `admin`, `adult` and `kid` (see `features.answer` below); `witty-host`
gives the same to a test with `Options::people(...)`, and its made-up people are Alex `"1"` (administrator), Sam `"2"`
(`maxAge` 12) and Robin `"3"` (`maxAge` 15, games off).

### Parental switches: `declares.parental` and what each guards

A module lists its switches in `declares.parental` (`id`, `label`, at most 4), and a profile's limits can turn each off. A thing says which switch guards it:

| Where | Field |
|---|---|
| `witty.json`: `views.<name>`, `extends.menus[]`, `actions[]`, `playerControls[]`, `players[]`, `readers[]`, `visualizer`, `settingsPages[]` | `parental` |
| screens file: `pages[]`, `worlds[].menu[]`, `sources[]`, `commands[]`, `navigation[]`, `settings[]`, `inserts[]` | `parental` |
| routes document: an operation (a socket and an upload are one) | `x-witty-parental` |

Each names one switch, by its id. A thing also takes over the switches of what it opens or calls: an entry, those of its `run`'s route, page or view; a command, its route's; a player or reader, its view's and its stream's; a menu entry of `navigation`, its page's; a settings page with `launch`, that page's; a view's `fallback` page, the view's.

Not guarded, and why: `extends.setup`, `jobs`, `scan`, `checks`, `diagnose` and `doctor` are the administrator's or the server's, with nobody's limits; `declares.libraryKinds` and `mediaKinds` are names, and who sees a library is the server's to say; `notifyKinds` are sent by the module, which asks `cx` first; `provides` is called by modules, not people; `presets`, `components`, `cardStyles`, `theme` and `worlds` (their looks, not their menus) are what pages are made of, and the sources and commands in them are guarded themselves; `routes` of the screens file and `corner` follow their page and view.

While a switch is off for the person:

- The host refuses **before the module is asked**.
- A page, view, menu entry, action, player, source or command is in **no list**, and asking for it directly answers **exactly like one that doesn't exist**, so its name isn't given away. Sections, buttons and actions that show or open it are left out wherever they are, the server's own pages too.
- A route or socket answers **403 `WM2012`**.
- It holds for every way in: a direct address, links between pages, search, sections put on other pages, a signed view address (checked when it is signed **and again when it is used**), sockets, uploads, and a page left open while the switch changes (`user.limits.changed`).
- A host that doesn't know the person's limits treats every switch as off. So does it a switch that `declares.parental` doesn't have.

What it doesn't do:

- **An older host can't guard anything.** It refuses a `witty.json` with a field it doesn't know, and ignores `x-witty-parental`: set `server` to a range that starts at a release that knows these, and keep the module's own check (the person's `limits` in `cx`) for anything that matters.
- **A call with no person** (a job, an event) isn't guarded. A job that acts for someone asks for their limits itself.
- **A view's own calls** aren't known to the host by the view: put `x-witty-parental` on the routes that only a guarded view calls.
- The runtime (`witty`) refuses the same again as a second line: commands, sources, routes, sockets, a book reader's routes and `playOpen`, by the same reading of the module's files as the host's (`witty_doc::parental`).
- A socket, a media stream or a route's answer that is still going when the switch is turned off is ended: the socket closes with 1008 and `WM2012`, the stream stops.

### What is for some kinds: `kinds`

An entry of `extends.players`, `readers`, `menus` or `actions` may say `kinds`: the library or media kinds it is for,
of the server's own (such as `games`, `movie` or `books`) or the module's `declares`. `witty check` says `WM1099` for
any other. A profile's limits turn kinds off as `game`, `video`, `music` (which has radio, podcasts and audiobooks)
and `read`.

- An entry whose every such kind is off for the person isn't offered to them, and asking for it directly is refused by
  the host and by the module's runtime, exactly as for a switch. A kind no profile switch is about, such as a module's
  own, doesn't keep an entry that also names one that is off.
- A view, page or route that **only** entries with `kinds` open or call is for those kinds too. What something for
  everyone also opens (another entry, a command, a menu entry of the screens file, a settings page) stays.
- Limits the host doesn't know are all off.
- A player whose `kinds` are all the module's own goes by its `mediaKinds` for limits: one for `rig` libraries that
  plays `game` items goes for a person with games off.
- **A player or reader competes only for its kinds.** Among those that take an item, one that names the library's kind
  beats one that names the item's kind, which beats one with no `kinds`; among equals the administrator's order
  decides.

`witty check`: `WM1095` a switch that isn't declared, `WM1096` (warning) a switch that guards nothing, `WM1097` (warning) a source, command or route that only guarded things use and isn't guarded itself. A module that uses none of this is as before.

## Reactions

A module that likes and dislikes items (favourites, a thumbs up) uses two capabilities, each of medium risk:
`reactions.read` and `reactions.write`.

- **`Item.reaction`** is -1 (disliked), 0 or 1 (liked) for the person the call acts for. It is there only with
  `reactions.read` and a person on the call.
- **`PUT /v1/items/{id}/reaction`** with `{value: -1|0|1}` (`reactions.write`) sets it for the call's person, and 0 takes
  it away. A call without a person is 400 with WM4050, another value 400 with WM4051, an unknown item 404.
- **`listItems?reaction=1`** (or `-1`) lists only the items the person liked (or disliked). It needs `reactions.read` (403
  with WM2003 without), a person (WM4050) and a value of 1 or -1 (WM4051).
- **`item.reaction.changed`** `{item, person, value}` tells a module with `reactions.read` (subscribing to it needs the
  capability, as for `scans.read`: WM2002) that a reaction changed, whoever changed it.
- `witty-host` has `h.react(item, person, value)`, which does what the person's own call does and sends the event.

## Tasks

A module that does something long (an import, a download, a rebuild) shows it on the server's Tasks page with the
capability `tasks` (low risk), and an administrator may cancel it from there.

- `POST /v1/tasks` with `{title, detail?, cancellable?}` (title 1 to 80 characters, detail at most 200) is 201 with
  `{id}`. The task starts running.
- `PATCH /v1/tasks/{id}` with `{progress?, detail?, state?, result?, report?}` is 204. `progress` is 0 to 1, `state` is
  `running`, `done`, `failed` or `cancelled` (the last three end the task), and `result` is a line on how it ended, at
  most 200 characters. `report` is only for a [diagnose](#diagnose). A task that has ended, or that another module
  made, is 404 with WM4001.
- **At most 16 open** (running) for a module: a 17th is 429 with WM4033. A task that ended makes room.
- **Open tasks fail when the module stops**, with the result "the module stopped".
- **Cancelling:** with `cancellable: true` the page shows a cancel button. When it is used, the host sends the module
  the event `task.cancelled` with `{id}` (subscribe to it: it needs `tasks` or `diagnose`). The host doesn't end the
  task: the module stops its work and must still `PATCH` `cancelled` (or `done` or `failed`).
- `witty-host` has `h.tasks()` (every task with its state), `h.cancel_task(id)` (sends the event, and refuses a task that
  isn't running or wasn't made `cancellable`) and `h.client_as_module(module, capabilities)` to try another module's
  tasks.

## Diagnose

An administrator may have a module look at a folder or file and report on it, such as a disc copied to a folder or a
disc image, from the server's diagnostics. The manifest says what may be picked:

```json
"extends": { "diagnose": {
  "kinds": [
    { "name": "dvd", "title": "DVD folder", "markers": ["VIDEO_TS"] },
    { "name": "image", "title": "Disc image", "extensions": [".iso"] }
  ],
  "options": "diagnose-options.json"
} }
```

- **Kinds:** 1 to 32, each with a `name` (sent to the module) and a `title` (what the administrator reads). `markers`
  are plain names of folders or files directly inside a picked folder (no `/` or `\`, not `.` or `..`), and
  `extensions` endings such as `.iso` of a picked file. `witty check` says WM1073 for anything else, and WM1008 for a
  name twice.
- **`options`:** a JSON Schema file of the choices the administrator makes, in the form of the settings schema (an
  object with properties). They come in `DiagnoseRequest.options`.
- **`process`:** the one that answers, the main one when left out.
- **Capability `diagnose`** (medium): read-only access to the path picked, for that task only. The process that
  answers needs it among its own permissions, and the module subscribes to `task.cancelled`; `witty check` says
  WM1072 when either is missing, or when `options` isn't an object with properties.

**How it runs.** The host makes a task on its Tasks page, which can be cancelled, and sends the module API's
`POST /v1/diagnose` with `{task, kind, path, options}`. The module answers 202 at once, and reports with the
[task API](#tasks): `PATCH /v1/tasks/{task}` with progress and detail while it works, and last
`{state: done, report}`, or `failed` with a result. With `diagnose` it may patch only that task. The report is a
`DiagnoseReport`: `{summary, checks: [{id, title, status: ok|warn|fail, detail?}]}`, a line of 1 to 200 characters
and at most 500 checks; a task that ends `done` without one, or with a report that doesn't fit, is refused with 400.

- **Cancelling:** the administrator cancels from the Tasks page, and the host sends `task.cancelled` with the task's
  id. The module stops and patches `{state: cancelled}` **within 10 seconds**; otherwise the host fails the task with
  WM4060.
- **Going quiet:** a running diagnose task that gets **no patch for 60 seconds** is failed by the host with WM4060,
  and any later patch of it is 409 with WM4060. Report progress at least every minute.

In Rust, `Module::diagnose(|cx, req| async { .. })` answers with the `DiagnoseReport`: the runtime answers 202, runs
the handler after, and ends the task with the report (or failed with the problem, or a report of more than 500
checks). `cx.task_progress(&req.task, 0.5, "Reading the titles")` reports how far it has got. On `task.cancelled`
for a diagnose it is running, the runtime stops the handler and patches `cancelled` itself; a module that hears
`task.cancelled` for its own tasks too still gets the event.

`witty-host` has `h.diagnose(kind, path, options)`, which makes the task, sends the call and waits for the report;
`h.start_diagnose(..)` and `h.wait_task(id, within)` to do it in steps; and `h.cancel_task(id)`. `Options::durations`
shortens the 60 and 10 seconds for a test (`diagnose_stall`, `diagnose_cancel`). `witty test` runs
`diagnose.report` (a temporary folder for each kind, with its markers, or a file with its first ending: done with a
report within a minute) and `diagnose.cancel` (cancelled at once: ended `cancelled`, or `done` if it was quicker,
within 10 seconds). It doesn't wait out the 60 seconds on a real module; witty-host's own tests try that with a
module that stops reporting.

## Uploads

An app may upload a file for an action of a module's page (WittyTV's recordings, say): it sends it to the server,
`POST /api/v2/uploads?action=<screen>/<name>`, which takes in at most the action's `maxMb`, and the server runs the
module's command with `params.upload` set to the upload's id.

- **`GET /v1/uploads/{id}`** (`readUpload`) reads it. It needs no capability: holding the id from its own command is
  the grant. Only the module whose command got the id may read it; for any other, and for an id that is unknown or
  has expired, it is 404 with WM4001, so a module can't learn what others were sent.
- The body is **streamed**, with `Content-Type` (what the app said), `Content-Length` and `Accept-Ranges`, and
  `Range` is honoured (206 with `Content-Range`, 416 for a range that can't be given). The header
  `witty-upload-name` is the original file name, sanitised (no folders, no control characters, at most 255
  characters) and percent-encoded as UTF-8.
- It can be read **until 10 minutes after the command answered**, and never more than **an hour after the upload**.
  Then the host deletes it.
- In Rust, `cx.upload(&req)` reads the command's upload, and `client.upload(id)` or `client.upload_part(id, from, to)`
  any upload the module was given; each gives a `witty::Upload` with its `name`, `content_type` and `length`, and
  `next().await` for its bytes as they come.
- `witty-host`: `h.upload(bytes, name, content_type)` keeps a file and gives its id, and `h.command` with
  `params.upload` (or `h.upload_command(person, name, screen, id)`) gives it to the module. `Options::durations`
  shortens the 10 minutes and the hour for a test.

## Backup, restore, export and removal

`data` in the manifest says what of the module is kept: `backup` is `settings` (only what the host keeps for the module), `library` or `saves` (its data folder too), or `none`. The cache folder is never kept, and secrets never are. The module hears of each step, and its error stops it:

| What happens | The calls, in order | When one fails |
|---|---|---|
| Backup | `lifecycleBackup` (finish writing; answer `extra`, the paths beside `db/` and `files/` to keep), the copy, `lifecycleBackedUp` with `worked` (always sent) | No backup is made |
| Restore | `lifecycleRestoring` (close the files), stop, the data folder is replaced, start, `lifecycleMigrate` if the backup is of an older format, `lifecycleRestore` | The data that was there is put back |
| Export | `lifecycleExport`, only with `data.export`: a zip, without secrets | Nothing is given |
| Removal | `lifecycleUninstall` with `removeData`, stop, and then the data goes if it is to | The module and its data stay |

`removeData` is the administrator's answer with `data.uninstall: ask`, and no answer keeps the data. A path of `extra` that leaves the data folder, by `..` or through a link, stops the backup. In a `witty` module these are `backup`, `backed_up`, `restoring`, `restore`, `export` and `uninstall`. A test does them with `WittyHost::backup`, `restore`, `export` and `uninstall`.

## Why a module can't do something now

A module answers any call it can't do now with a problem of one of four codes. A host has its own words for each, so a person reads the same thing from every module:

| `witty::Failure` | Code | Status | What a host does |
|---|---|---|---|
| `Busy(time)` | WM4053 | 503, with `retryAfter` and `Retry-After` | Tells the person when to try again. A job runs again after that time, and an event waits |
| `Off` | WM4054 | 403 | Says that part is turned off |
| `NotSetUp` | WM4055 | 409 | Leads an administrator to the module's setup |
| `Lacks(what)` | WM4056 | 424 | Says what is missing: `detail` names it |

`Err(Failure::Busy(Duration::from_secs(60)).into())` is the whole answer, and `Problem::failure()` reads one, such as what a shared feature's provider said.

**Log topics:** `declares.logTopics` lists the topics an administrator can turn on for more detail. Each is **off** until then. A process is told which are on as it starts (`logTopics` in the first line the host writes to it) and, while it runs, each time that changes (`PUT /v1/log/topics`, `setLogTopics`). A `witty` module does both by itself: `witty::log("info", "scan", "20 files")` writes nothing while `scan` is off, and `witty::logs("scan")` says whether it is on. Errors and warnings are always written. Any other program writes one JSON object a line on standard error, `{"level": "info", "topic": "scan", "message": "20 files"}`, and answers `setLogTopics`. The host filters by `topic` and `level` too, so a line of a topic that is off isn't kept. A topic that isn't declared is a field like any other. `WittyHost::set_log_topics` turns them on in a test.

## Containers

A module that runs programs in containers asks for the capability `containers`, and lists **every image** it runs, with a tag that says the version or a digest (WM1092), and the engines it works with:

```json
{ "capability": "containers", "why": "Runs the emulators.", "images": ["registry.example.org/emulator:1.4.2"], "engines": ["podman", "docker"] }
```

`getContainerEngine` says whether an engine answers on this computer **now**, which it is, its version and the address of its API; or `there: false` and why, in words for an administrator. The module talks to the engine itself.

- **Nobody's computer gets an engine without them.** The host doesn't install, start or update one, and neither may the module. Say on the module's page or in a setup step that it is needed; the administrator installs it. Until then answer `Failure::Lacks`.
- The capability is high risk: whoever controls the engine controls the computer. The host shows the images at consent, and lets the module reach the engine's socket only with it.
- `WittyHost` looks for a real engine; `Options::container_engine` gives a test one, or none.

## API routes

`witty.json` `routes`, an OpenAPI 3.1 document. The server mounts each route at
`/api/v2/modules/<id>/<path>`. The server answers four paths there itself, so a route can't start
with them (`witty check` says WM1032): `files/`, the files `witty.json` declares (`extends.*` files and
asset folders, such as a module's own pictures), `settings/`, the module's settings pages, `views/`,
the module's views, and `storage/`, what its views keep.
A playback the host starts for a module is at `/api/v2/playbacks/<session>/index.m3u8`, and a still
at `/api/v2/stills/<id>.jpg`. Before the module hears of a request, the server checks:

- who may call it (`auth`);
- the profile's feature and screen time;
- the item;
- body size and time limits.

See `docs/MODULES-API5.md` in WittyMediaServer.

### Which process answers a route: `x-witty-process`

A route is answered by the main process unless its operation says `"x-witty-process": "<name>"`, a
process in the manifest. The host starts that process on the first call (with `run: on-demand`) and
stops it when idle, each with its own limits and permissions. Use it for work that needs much more
memory or another program now and then, so the main process stays small: a disc's Java menus in a
process of 800 MB while the main one holds 96 MB. A name the manifest doesn't have is WM1005.

### A process that waits for an administrator: `optIn`

A process that does work only an optional permission allows says `"optIn": "<capability>"`, the
capability of one of the module's `permissions` that says `optional: true`, and lists it in its own
`permissions`. The host never starts the process while an administrator has refused that
permission: a call routed to it, or a socket opened to it, is refused with 403 and WM2003. `witty
test` doesn't count its memory in the module's low-end budget (still holding it to its own
`limits.memory`). The reason an administrator reads at consent is the permission's own `why`. It
can't be `run: always`. Anything else is WM1031.

### The device behind a call: `RequestContext.device`

A call made for an app's session carries `device: {kind, platform}` in its context, which a handler reads as `cx.device()`: `kind` is `tv`, `phone`, `tablet`, `desktop` or `web` (the words of a view's `hello.device`, as `platform` is of its `hello.platform`), and `platform` is `ios` (an iPad too: its kind is `tablet`), `tvos`, `macos`, `android`, `androidtv`, `windows`, `linux` or `web`. It is absent for jobs, events and the host's own calls, so a handler must cope without it.

### A socket from one process to another: `openSocket`

A route that says `"x-witty-socket": true` and `"x-witty-process": "<name>"` is also a socket one
process of the module can open to another, such as a main process and an on-demand Java process
that talk both ways. The Host API's `GET /v1/sockets/{operationId}` is a WebSocket upgrade (a
handshake must be a GET), and in the Rust SDK it is

```rust
use witty::HostSockets;
let mut s = cx.host_as_module().socket("bdj-link", &[("id", "7")], &[("x", "1")]).await?;
s.send("hello").await?;
let reply = s.recv().await;
```

- The route's path and query go in the `witty-socket` header (base64url JSON, the same as a view's
  socket); the SDK sets it. The host relays to the process that answers the route, starting it when
  it isn't running (`Process::acquire`); an open socket keeps it from an idle stop.
- It answers in the other process like a view's socket, in `Module::socket`.
- Only the module's own processes may call it, with their own token. A socket to the calling
  process itself, and a route that isn't an `x-witty-socket` GET route, are 400 and WM3002; an
  operation the module doesn't have is 404 and WM3007; a process that won't open it is 502 and WM3005.
- It is held to the limits of a view's socket: messages of 1 MB (WM5008), 30 quiet seconds with
  pings (WM5009), 64 open at once (WM5007).

### Who may call a route: `x-witty-auth`

In a module API 7 routes document every operation says `x-witty-auth`, and it is one of four
words, nothing else:

| Value | Who |
|---|---|
| `user` | anyone signed in |
| `admin` | administrators |
| `ticket` | whoever holds a ticket the module got from `createTicket` |
| `host` | the host itself, in-process, for its own reads (see below) |

There is no `public` and no `adult`. A route only an adult may use is a `user` route whose handler
looks at `Person.profile` (and `limits`) in `Cx::person()` and answers 403 itself; the server's
profile rules for items and screen time are asked with `itemsAllowed` and `startSession`.
`witty check` refuses a route without one of the four (WM3011).

A `host` route is called only by the host, for the host's own feature reads. The server never
mounts it at `/api/v2/modules/<id>/`, so apps and sessions can't reach it (to a person or a
ticket it is 404, as if absent), and it needs no ticket. It can't be a socket (WM1017), a player's
`stream` (WM1020) or be tried by `witty test` (`routes.answer` says "is for the host only, so it
isn't tried here"). Its use: a module that provides a shared feature gives the host a byte route,
and a module that uses the feature has the host read it in a transcode (below).

### Transcode from a feature provider's route

The Host API's `transcode` takes one more source besides `item`, `input`, `route`, `playout` and
`stream`: `feature: {"name": "example.weather", "route": "/stream/3"}`.

- `name` is a feature the calling module lists in `uses` (and has `features.use`); otherwise 403
  WM2003. No module that provides it is 404.
- `route` is a path of the provider's own routes: it starts with `/`, is at most 512 characters,
  and has no query and no `..` segment (400 WM3002). The route isn't there is 404.
- The host picks the provider as feature calls do and reads that route with GET as an MPEG-TS
  input. A route marked `x-witty-auth: "host"` is allowed (that is what it is for), and so are routes
  of other kinds. There is no ticket to pass.
- Ending the session (or its idle end) ends the read. It goes with `live` and the HLS or file
  outputs like `route`, and records like `stream`: an `mpegts` output to `data:` or
  `folder:<setting>/…`, with `append`, and not with `live`. It never goes with `still`.

WittyHost: `Options::provide_route(feature, route, bytes)` fakes the provider's route (the feature
has to be faked with `provide` too), and `WittyHost::session_feature_read(session)` gives the
`FeatureRead { feature, route, bytes }` a session reads, or nothing once it ended.

### Setup steps: order, new versions, skipping

An `extends.setup` entry may also say:

- `after: "<step id>"`, the step it comes after (`witty check` says WM1022 for an id that isn't another step of the list). A step with no `after` is where it is listed.
- `version: 2`, a whole number from 1. When the module raises it, the server shows the step **again**, even to an administrator who finished it before.
- `later: "In Settings, under Connections."`, at most 80 characters: what an administrator is told when they skip the step for now.

### Settings pages, groups and addresses

The server draws a module's settings. The manifest says how they are laid out; the module draws nothing.

- `settingsPages: [{ id, title, after?, keywords?, notes? }]`, at most 4. `after` is the id of one of the server's own pages or sections it comes after; `keywords` (at most 16 words) are what the server's settings search finds it by; `notes` (at most 4 of `{ label, text }`) are drawn at the top.
- A property of the settings schema says `"x-witty-page": "<page id>"`. One without goes on the **first page**. An id that isn't in `settingsPages` is WM1023, and two pages with one id is WM1008.
- A property may say `"x-witty-group": "Playback"` (1 to 60 characters, WM1025 otherwise). Groups are drawn in the order they first appear, **inside the property's page**.
- `"format": "uri", "x-witty-egress": true` on a **server** setting (never one with `x-witty-scope: person`, WM1024) lets the module reach **the host of the address an administrator saves there** through the egress proxy, in addition to `network.hosts`; it needs the `network` capability. The server shows it at install as "addresses an administrator types". `witty_hostkit::egress::Allowed::for_module(hosts, any, lan, typed)` builds the allowlist from them: a typed name is allowed for its host only, and a **private address is refused unless the module has `network.listen.lan`** (never this computer or the link-local range).
- `declares.logTopics` is `[{ id, label, description? }]`; a string is no longer a topic. How a line names one is in [Why a module can't do something now](#why-a-module-cant-do-something-now).
- `extends.scan.extensions` may list up to 256 endings.

### The visualizer's files

`extends.visualizer: { effects, library, transitions, palettes }` names files or folders of the package (each optional, at least one). `witty check` makes sure they exist (WM1004), `witty pack` includes them, and the host serves them to the apps as module assets. What is in them is the visualizer's own format, not the SDK's.

Pure red is shown as raspberry red, because flashing red can trigger seizures. That holds for every effect: the app's flash guard does it (`witty-visualizer-core`, `guard`), and no file of the package can turn it off.

### Players that go on after their view closes

An `extends.players` entry opens a view for media kinds. Add `stream: "<operationId>"` and the app's own player plays the media itself, so playback **goes on when the view closes**:

```json
"extends": { "players": [ { "mediaKinds": ["video"], "view": "player", "stream": "streamItem" } ] }
```

- The operation is a GET route of the module with `x-witty-auth` `user` or `ticket` that takes the `item` (a query parameter, or in its path) and answers a `Range` as a file does. `witty check` says WM1007 for a route that isn't there and WM1020 for one that isn't such a GET route.
- While the view is open it is the player's screen (it may show controls, lyrics or a queue). `witty.play(item)` in a view **hands the item over** to the app's player, which plays from that route. A player with no `stream` is only its view, and playback stops when the view closes.
- WittyHost and WittyStudio show which route each player would use (Studio's Players section).

### Playing without a page: `open` and `playOpen`

A module needs no view to have something played: a station, an episode, a live address. Its `extends.players` entry says `open: true`, and the app's own player plays what the module answers:

```json
"extends": { "players": [ { "mediaKinds": ["radio"], "open": true } ] }
```

- The host calls **`playOpen`** when a person plays an item of `mediaKinds`, or a **key**: the module's own name of something that isn't an item, such as `station/7`. A view plays a key with `witty.play({ key })`, and a module's page with its `play` action. In a `witty` module it is `Module::play`.
- The answer says the `kind` (`video` or `music`), the `stream`, the `title`, and what else there is: `subtitle`, `picture`, `contentType`, `duration`, `rating`. `stream` and `picture` are **GET routes of the module's own with `x-witty-auth: ticket`**, as paths; the host adds the ticket. An address elsewhere is refused (WM4058): the module fetches it under its own network permission and passes it on.
- The ticket is for the stream's path and what is under it. A playlist's segments need a ticket in their own addresses: `createTicket`.
- `live: true` has no time line. `keep: true` has the host keep where the person stopped, for an item in its history and for a key beside it, and give it as `at` the next time.
- `item`, for a key, names the item **whose history it is**, such as the episode a stream is of. The person must be able to see it. With `keep`, the player's reports of how far it got (every 10 seconds, and at pause and stop) go to that item's history, and the next time it begins there. `at` is where to begin when the module knows better.
- `next` and `previous` name an item or a key each: the player goes on with `next` when this ends, and the host asks `playOpen` again for it. A module that knows every stream of a list gives them all: `queue` (at most 500) with `start`, which of them this is. `next` and `previous` of the last and the first go on past its ends. What the person may not play is left out of it. A key may say which list it was in, such as `station/7?row=jazz`, so the module knows what comes next.
- `nowPlaying` is a GET ticket route that answers `{ title?, subtitle?, picture? }`: it is asked every 15 seconds while the stream plays, and 204 says that nothing changed. A module that knows when the song changes uses `changeSession` in its place.
- `ttl` is how many seconds the addresses are good for: 120 to 21600, and 6 hours without it. 60 seconds before that the app gets new ones for the same session, after the host checked again that the person may play it: from the module's `renew` route, which answers a `Playing`, or without it the same routes with a new ticket. A stream that is being read isn't cut.
- `cast` says that it may be sent to another device, which plays the same addresses without signing in, and `muted` that it starts without sound.
- `session` in the call is the play session. With the capability `sessions`, `changeSession` changes the `title`, `subtitle` and `picture` while the stream goes on: a station's next song. An empty `subtitle` takes it away, and an empty `picture` goes back to the first one. `session.stopped` says that it ended.
- **Limits hold first.** The host checks that the person may see the item, their screen time and what kinds they may play, and the `rating` of a key: one that is over their age limit, or that the host doesn't know, isn't played for a person with a limited profile.

A page's `play` action names a key with `{ "module": "<id>", "key": "station/7" }` in its `params`. The app posts it to the host, which answers a `play` action of a stream with the same names ([actions.md](screens/reference/actions.md#play)).

An entry has a `view`, a `stream` or `open`, and not both of the last two (WM1090). `WittyHost::open_play`, `play_on`, `renew_play`, `now_playing`, `play`, `play_at` and `stop_play` do in a test what an app's player does.

### Readers that take books apart

An `extends.readers` entry opens a view for file formats. Add `book: true` and the module also takes the books apart: for an item whose format the entry lists, the host asks the module's `x-witty-auth: "host"` routes `readerInfo` (`GET /reader/{item}/info`), `readerPage` (`GET /reader/{item}/pages/{n}`, image bytes), `readerChapter` (`GET /reader/{item}/chapter?path=`, sanitised HTML) and `readerSearch` (`GET /reader/{item}/search?q=`) for what the view's `witty.reader.*` calls need. The host keeps the file, annotations, progress, settings and definitions. A missing or wrong route is WM1033. The contracts of the four are in [VIEWS.md](VIEWS.md) ("Readers"). The module reads the book with `readItemFile` and `Range`, at most 4 MiB a call.

### Tickets, for players that can't sign in

A player fetching an HLS playlist and its segments carries no sign-in. The module marks the
routes that serve them `"x-witty-auth": "ticket"`, and when it hands out an address it asks the host
for a ticket first:

```
POST /v1/tickets   {"path": "/hls/news", "ttl": 3600}      (no capability needed)
→ 201              {"ticket": "wtk_…", "query": "ticket=wtk_…"}
```

The module puts `?ticket=…` (or `&`, after another query) on the playlist address and on every
segment address in the playlist. The host checks the ticket on `ticket` routes: made by this host
for this module, the request path is `path` or below it (`/hls/news` and `/hls/news/seg-1.ts`, not
`/hls/newsroom` and not anything with `..`), and `ttl` (1 second to 6 hours) hasn't run out. The ticket
is for a path prefix, not for one route, so one ticket serves a playlist and all its segments.
`person`, when given, is who the route then acts for (its `Cx::person()` and its host calls); it can
only be the person the call itself acts for, and a call that acts for nobody (a job, an event) may
name any person of the server.

### Streaming and Range

A module's route may stream its answer, honour `Range` and answer `206 Partial Content` with
`Content-Range`, and the host passes the request headers (`Range`, `If-Range`) and the answer
(status, `Content-Range`, `Accept-Ranges`, `Content-Type`, the stream itself) on unchanged. The
host never buffers a whole answer, so a route can serve a large file or a playlist that grows. The
host adds only `X-Content-Type-Options: nosniff` and removes what is between it and the caller
(cookies, `Authorization` and `Witty-*` headers).

**Route answers are streamed and have no size cap**, in constant memory: whatever a route answers to an app or a
view goes through as it comes, with its `Content-Type`, `Content-Length` and, for a 206, `Content-Range`, and the
caller's `Range` goes to the module. **JSON the host reads itself is capped**: the answers it checks before it uses
them (a page command's Answer, a source's page, a reader's info and search) at 8 MB, as a JSON body of a Host API or
Module API call is. A request body of bytes is held to the route's `x-witty-max-body` (1 MB when it says none), or has
no cap with `"x-witty-body": "stream"`; the module reads either piece by piece with `witty::web::BodyStream`.

A route may also say what it is held to. `x-witty-timeout` (such as `45s`) is the longest it may take, and
`x-witty-max-answer` (such as `4MB`) the most it may answer; the host ends one that goes past. A ticket route
with `"x-witty-csp": "sandboxed-page"` is served as a sandboxed page. A user or admin route with
`"x-witty-confirm": true` is for an action the person confirms with their password: see
[Actions that need the password](#actions-that-need-the-password).

### Actions that need the password

A route says it with `"x-witty-confirm": true`, and a page command with `"reauth": true` in the module's
screens.json; a command that calls a route needs both (WM1094). Then the app asks the person, and only the
server checks what they typed:

| Where it starts | How the password travels |
| --- | --- |
| A button of a page | The button's action has `reauth: "password"`, or `"passwordAndCode"` for someone who signs in with a second factor, whatever the page says. The app posts the command with `params.confirm`, `{ password, code? }`. The server takes it out before the module gets the params |
| A view | `witty.call('deleteCore', { confirm: 'This deletes the core.' })`. The app asks, with those words, and sends the request with the headers `x-wms-confirm-password` and `x-wms-confirm-code`. A view can't set headers, and never has the password |
| An app's own request | The same headers |

The module hears only `cx.confirmed()`, which is true only when the server checked the password with this
request. Without one the answer is 403 WM4062, and with a wrong one 403 WM2011: the module isn't called. Wrong ones are counted as at sign-in: after a few, each has to wait longer (429 WM2013 with `Retry-After`), and until then a right one is refused too. They count for the person who is signed in and nobody else, and a restart doesn't end a wait. An app
that gets WM4062 for something it didn't expect asks for the password and sends the request once more. An app or a
host that doesn't know any of this refuses, and so does an app on its own, which has no passwords. A server slows
down guesses as it does at sign-in.

### The module's id, and where its routes are

A process is started with `WITTY_MODULE`, the module's id, beside `WITTY_PROCESS`. In Rust, `cx.module_id()` (or
`witty::module_id()`) gives it, and `witty::routes_base()` gives `/api/v2/modules/<id>`, where the server serves the
module's routes: a route `/clips/{id}` of the routes document is `{routes_base()}/clips/4` to an app or a view.

### Copying the video: `TranscodeRequest.copyVideo`

`copyVideo` asks for the video stream as it is, and a host may not ignore it in silence: the answer has `videoCopied`, and `videoNotCopied` with the reason when the picture has to be made anew (a `maxHeight`, burned-in subtitles, deinterlacing, a slate or a squeeze in the playout, or a source the player can't take).

### High dynamic range, picture height, and a disc's second streams

- `maxHeight` goes for **every** source, a disc's `media` too: the tallest picture to make. `changeTranscode` changes it while the stream plays.
- `hdr: "keep"` passes a picture in high dynamic range on as it is; `"normal"` maps it to the normal range. Without it the host decides by what the player shows.
- `secondAudio: { audio, media?, at?, gain? }` mixes a second sound into a disc's `media`, such as a commentary. `secondVideo: { video, x, y, width, media?, at? }` shows a second picture over the first, with its place as shares of the first's size. Each is read from the request's own `media`, or from ranges of its own in the same item's files. Those are **checked as the first's are**, and the host's encryption guard is on every pack of them.

A host that can't do one of these answers 501 and WM4061. It never plays the first alone without saying so. `Options::plain_pictures` makes a `WittyHost` that can't.

### Whether a stream still runs: `getTranscode`

`getTranscode` (`GET /v1/transcode/{session}`) answers 204 while a session **this module** started is running, a recording too. One that ended, never was, or is another module's is 404. Asking doesn't keep it going.

### When a person's limits change: `user.limits.changed`

A module with `users.read` may subscribe to `user.limits.changed`. It says **who** (`user`) and never what changed: ask `itemsAllowed`, `ratingsAllowed` or `getUserLimits` again for what is running for them, and end what they may no longer see. A subscription without `users.read` is WM2002. `WittyHost::change_limits` changes a person's limits in a test.

### Where a device reached the server: `cx.reached()`

A request, and the opening of a socket, say in `reached` which `host` and `port` the device used, when the server knows: for an address the module gives the same device, such as one for a second screen. The server says only an address it accepts itself (its own checks of the Host header, and the proxies it trusts). Never decide with it what somebody may do. `cx.away()` is there for sockets as for requests. `WittyHost::set_reached` sets it in a test.

### What a person's limits are: `getUserLimits`

Who asks comes with their limits: `limited`, `maxAge`, `kindsOff`, `channelsOff` (`library`, `tuner`) and `limits`, the module's own parental ids that are off. For a job or a stream that runs on, `getUserLimits` (`GET /v1/users/{id}/limits`, `users.read`) answers the same fields as they are now, and nothing else about the person. Another module's parental ids are never in it, though they count in `limited`.

**No answer means every limit.** On an error, a timeout or 404 a module leaves out everything a limit could leave out. In Rust, `cx.limits_of(person).await` does so: `limited()`, `max_age()`, `kind_off(kind)`, `channel_off(kind)` and `parental_off(id)` all say the strictest thing when the host didn't answer. `cx.person_limits()` is the same for who asked.

`seesPlaces` on who asks says whether they may see where photos and videos were taken, as the server's administrator set it (`cx.sees_places()`). Left out means no. It is about privacy, not about age, so it isn't among the limits and doesn't count in `limited`.

### Announcing what is next over the credits: `PlayoutEntry.squeeze`

An item of a playout list may have `squeeze: { next: { title, image?, picture?, at? } }`. From the item's **credits marker** to the end of the entry the host shrinks the picture and shows beside it what comes next, with the sound going on. `next` is what a slate's `next` is, and is checked the same way. An item whose credits aren't known, or that ends before them, plays as it is: the host never guesses. A slate has no squeeze. `WittyHost::session_squeezes` says where they are.

### Media out of a route of the module: `media` with `route`

A disc inside another file, such as an image in an archive, has no file of its own for the extents to name. Give `item`, `media` and `route`: the host reads the extents, `[0, offset, length]`, from that GET route of the module. It asks with `Range`, over the module's own socket, and follows no redirect. Every answer is 206 with the exact `Content-Range`, and with the same length and the same strong `ETag`. Otherwise the request is refused with WM4063, and a session that runs ends with `transcode.ended` and the reason `source`. The item says who may see it, as with a file, and `transcode` is all it needs. `WittyHost::read_media` reads as the server does, for a test.

### Starting without a wait: `TranscodeRequest.warm`

`warm: true` makes the first segment at once, for what is likely to play next. Nobody asking for it for 60 seconds ends it like any session, and it counts among the sessions until then: warm one, not a list. When there is no room for another session, one that somebody plays ends the oldest warm session nobody asked for yet, and a warm one is refused as busy (503 WM4053). `Options::most_sessions` sets how many a `WittyHost` lets run.

### Saying what an item is: `ItemPatch.kind`

`updateItem` with `kind` changes an item from one of the server's kinds to another, such as `movie` to `show`. It is for an item of a library the module holds, or one its scan hook identified, and for the kinds `extends.scan.itemKinds` lists. A kind an administrator chose stays (409 WM4065). A person's limits follow the new kind at once, and `library.items.changed` is sent once.

### Rating an item: `ItemPatch.rating`

`updateItem` with `rating: { system, value }` rates an item of the module's own, the same items `kind` may be given for, and every person's age limit holds it from then on. A rating an administrator chose stays (409 WM4069). One the host doesn't know hides the item from everyone whose profile is limited, and a rating can be changed but not taken away.

### Stopping a stream: `TranscodeRequest.length`

`length` (seconds, more than 0) stops a stream that long after its `start` (or 0): the host ends the playlist at the
cut with `#EXT-X-ENDLIST`, so a player sees the end there. It goes with `item`, `input` or `media` (a disc title is one
request with `media`, `start` and `length`), and not with `live`, `playout`, `stream`, `feature`, `route` or `still`.
witty-host honours it: its made-up playlist stops at the cut.

A disc's titles are named by their ids: `disc.titles[].id` in the item's detail is the module's stable title id (DVD
title number, Blu-ray playlist number; 0 = main), never a position in the list, and `TranscodeRequest.title` and
`PlayoutEntry.title` name a title by it.

### Reading a file the scan asked about: `readScanFile`

A module that identifies scanned files (`scanIdentify`) is sent a library, a path and a size, and often
needs the file's first bytes to say what it is (a header, a disc's volume label). It reads them with
`GET /v1/scan/files?library=<id>&path=<path>` (`readScanFile`, capability `media.read`); in Rust,
`cx.host().read_scan_file(&ReadScanFileParams { library, path, range }, HeaderMap::new())`, which gives
the response: its body is the bytes, and its `Content-Range` says which were given.

- **`Range` is required**, as `bytes=a-b` or `bytes=a-`. The answer is `206` with `Content-Range` and
  `application/octet-stream`, at most 1 MiB a call: a longer range is cut to 1 MiB and `Content-Range`
  says what was given, so a module reads on from the next byte. No `Range`, or one that can't be read
  (a suffix range, several ranges, an end before the start), is 400 with WM3002; a start at or past
  the end of the file is 416.
- **Only what the module was asked about**: a path the host sent to this module's `scanIdentify` in the
  last 10 minutes, in that library. Also a plain file directly in the same folder as such a path, found by its name
  (the `.bin` a `.cue` names, the `.img` and `.sub` beside a `.ccd`): give `path` with the sent file's folder in
  front. A file in a subfolder, `..` and another folder's file are refused, and the window is the sent file's: a
  sibling of a file sent 11 minutes ago is 404. A name with no exact match finds the one file beside it whose name differs only in ASCII case (`FILM.BIN` for `film.bin`), and none when two do. A claim's `Identified.files` is matched the same way: list the names as the sheet spells them, and the item gets the real names. Anything else (an unknown library, a path never sent, one sent more
  than 10 minutes ago, `..`) is 404 with WM4001, so the answer tells a module nothing about what
  else is on the server.
- `witty-host` has `h.scan_identify(library, kind, &[(path, bytes)])`, which asks the module as the
  server does and lets it read those files, `h.scan_folder_file(library, path, bytes)`, which puts a file beside them
  without sending it, and `h.advance(duration)`, which moves the clock on to try
  the 10 minutes.

### Writing files into a library: `library.files.write`

A module that makes files (a recorder, a ripper, a downloader) puts them in a library, and the library's
own scan makes the items. The capability `library.files.write` (high risk) lets it write into

- a **held library** it made with `createLibrary` and `"folder": true`, which gets a folder of its own, and
- a library an administrator picked in a setting `{ "type": "string", "format": "library", "x-witty-access": "write" }`
  (WM1050 for a setting that says `format: library` any other way), and
- in a call **for a person** (their delegated token, such as a photo they upload), any library that person may add files to. `Library.mayAdd` says which. The host asks it of the person as they are now, so one who may not is 403 with WM4048, whatever the module holds. `WittyHost::let_add` lets a person in a test.

`PUT /v1/libraries/{id}/files/{path}` (`putLibraryFile`; Rust: `witty::files::write`, `write_from` for a file on disk,
`write_body` for a stream). Write the `/` of `path` as `%2F` (the clients do). The body is streamed, never held
whole, and `Content-Length` is required (411, WM4047). The most a file may be is `libraryFiles.maxBytes` in the
manifest: 4 GiB when left out, 64 GiB at most (413, WM4046, decided from the length, before a byte is read).

- A path is relative, of 1 to 8 names; a name is plain (not `.` or `..`, none of `\`, `:` or NUL, at most 255 bytes).
  Anything else is 400 with WM4010. Nothing is followed that is a link, and the file stays inside the library's folder. Folders on the way are made.
- A file is never replaced: one already there is 409 with WM4043. A library that is read-only or has no folder is 409 with WM4044;
  a library the module neither holds nor was given is 403 with WM4048; a full disk is 507 with WM4045.
- `?ratingSystem=us-tv&rating=TV-MA` (Rust: `write_from_rated`, `write_body_rated`) gives the file a **content rating**, which its item has from its first moment: nobody whose limit it is over ever sees it, and one the host doesn't know hides it from every limited profile. An entry of `putLibraryItems` that names the file keeps it, unless it has a rating of its own.
- The answer is 201 with `{ item }`, or 202 with `{ pending: true }` when the scan takes over 30 seconds: `library.item.added` follows.
- `DELETE` of the same route takes away a file **this module wrote**, and its item. Anything else is 404 with WM4001.

### A written file as an entry's file: `LibraryEntry.file`

A file written with `putLibraryFile` becomes an item of its own. To make it the file of an item the module put there itself, such as an episode it has now downloaded, name its path in that entry: `putLibraryItems` with `file: "show/one.mp3"`. The item keeps its id, history and reactions, and the item the file made goes.

- Only a file this module wrote into that library can be named: any other is 404 and WM4059. Two entries can't share one.
- Items of written files aren't part of the set `putLibraryItems` replaces. One goes when its file is deleted, or when an entry takes the file in.
- `deleteLibraryFile` on an entry's file leaves the entry, without a file. An entry that no longer names its file gives it back: it is an item of its own again.

### The internet only: `network.internet`

`network.internet` (high risk, no `hosts`) is a way out to any name on the public internet and to nothing else.
The module's egress refuses private, loopback, link-local, CGNAT, unique-local, multicast and unspecified
addresses, after the name is resolved and again at every redirect. `network` with `any: true` still includes the local network.

### A rating on an entry

`LibraryEntry.rating` is `{ system, value }`, the rating value used everywhere else. The server holds the item to each
person's age limit by it, as for any item with a rating.
A host that has the call **holds the item to it everywhere**: what a person with an age limit lists, counts, opens and plays. It may refuse the call; it may not take the rating and ignore it. A rating the host doesn't know hides the item from everyone whose profile is limited.

### How `witty test` tries a route

`routes.answer` calls each route with the examples in its document: `examples` or `default` of each required parameter, and the `example` of the request body. For a body of bytes that example is text, or a file as `data:image/png;base64,…`. A route without them is skipped, and the test says which.

A route may have nothing to give until another was called: a person's picture, before they set one. It lists the error it answers then, and names the operation that sets it up:

```json
"get": { "operationId": "getPicture", "x-witty-auth": "user", "x-witty-test-setup": "putPicture",
  "responses": { "200": { "…": "…" }, "404": { "$ref": "#/components/responses/Problem" } } }
```

`witty test` calls `getPicture` and expects the 404 with a problem as its body, then calls `putPicture` with its example, then expects the 200. WM1075 is for a setup that isn't an operation, is a GET, or is for a route that lists no 4xx.

A route may need a feature that another module provides. `witty test` runs the module alone, so such a route may answer with an error, and that isn't a failure when all of this is so:

- While it answered, the module asked the host for a feature that its manifest `uses` and nothing provides here. The host saw the call: what the error says doesn't count.
- The error has a status the route's document lists, 4xx or 5xx but never 500, and a problem as its body.

The test names each such route and the feature, since what the route does with the feature there wasn't tried.

### How `witty test` opens views and starts programs

`views.load` opens each view once in a browser the computer has (Chrome, Chromium or Edge, or the one `CHROME` names), as an administrator, and a reader view for a book of one of its formats. The browser has no window, makes no sound and reaches nothing but the host. A view fails when it doesn't load within 10 seconds, throws an error, writes one to the console, or asks for a file that isn't there. A call the host or the module refuses with a 4xx is the view's to show: the library is a small made-up one. A picture from an outside host isn't loaded and doesn't count. Without a browser the test is skipped, and says so; one that is there and won't start is a failure. `CHROME_FLAGS` adds flags. All views together have 40 seconds.

`programs.start` starts each program of the module's own that is no process of it, with no arguments, an empty folder and no screen. It may end by itself with any exit code of its own, or run until it is asked to stop. A crash, a library that is missing (127), a Rust panic (101) or one that doesn't stop within 5 seconds fails. It runs on Linux, where nothing can open a window. The module's processes, helpers and optional ones too, are started and stopped by `process.start` and `process.stop`.

## Bundled native code

A module's users install nothing: a native library the module needs comes in its package, and
every part of it is credited, GPL parts above all.

**The helper.** A module program is a static musl program on Linux, which can't load a shared
library. Native code therefore runs in a **helper**: one of the module's `processes` that says
`"helper": true`. `witty pack` builds a helper dynamically linked, with the system's C library on
Linux (`x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`) and for the normal target on
Windows and macOS, and puts its program under `bundled/<os>-<arch>/` in place of `bin/`. A helper
whose build entry is a command gets `WITTY_HELPER=1` and `WITTY_TARGET`. A helper with no build
entry and no `Cargo.toml` is the program the module already has at
`bundled/<os>-<arch>/<name>`. The host starts a helper like any process (on demand or always,
with the same memory cap and sandbox), and the module reaches it only over a socket between its
processes (`x-witty-process` with `x-witty-socket`, opened with `GET /v1/sockets/{operationId}`).
The module's other programs never load native code, but for one: a program a room runs (`rooms`), such as a game
runner that opens a core, says `"loadsLibraries": true` in its build entry. It is then linked with the system's C
library too, and stays in `bin/`.

```json
"processes": {
  "main": { "limits": { "memory": "64MB", "cpu": 0.5 } },
  "decoder": { "helper": true, "limits": { "memory": "256MB", "cpu": 1 } }
}
```

**What a helper is given**, and no other process:

- `WITTY_BUNDLED`: the package's `bundled/<os>-<arch>/`. In Rust, `witty::bundled::path("libexample.so.2")`
  gives the absolute path of a file there, and refuses a name with a path in it, `.` and `..`.
- On Linux, `LD_LIBRARY_PATH` set to that folder alone. The host never adds a system library
  folder. Bundled libraries find each other by rpath `$ORIGIN` (Linux), `@loader_path` (macOS),
  or the same folder (Windows: `LoadLibraryEx` with `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR`).
- `WITTY_USER_LIBRARY`: the one library file an administrator supplied, read in Rust with
  `witty::bundled::user_library()`. It comes from the one settings property that says
  `"x-witty-user-library": true` (a string the server sets), and needs the high-risk, opt-in
  capability `native.userLibrary`, asked for as optional; consent says "A library you supply, at
  your own risk". The host gives it only to a helper granted that capability, and only when the
  path is absolute and names a regular file that is there; otherwise the helper gets nothing, and
  the module's log says why. That file is outside the package, so WM1041 doesn't apply to it.

**`bundled` entries** credit every native part, in `witty.json`:

```json
"bundled": [{
  "name": "libexample",
  "version": "2.1.0",
  "license": "LGPL-2.1-or-later",
  "source": "https://example.org/releases/libexample-2.1.0.tar.xz",
  "text": "licenses/libexample.txt",
  "files": {
    "linux-x64": ["bundled/linux-x64/libexample.so.2"],
    "windows-x64": ["bundled/windows-x64/example-2.dll"]
  }
}]
```

`license` is an SPDX expression, `source` an https address of this very version's source,
`text` the licence's full text in the module, `offer` (optional) a written offer of the source
in the module. `files` lists, per platform (`linux-x64`, `linux-arm64`, `linux-armv7`,
`linux-x86`, `macos-x64`, `macos-arm64`, `windows-x64`, `windows-arm64`, `freebsd-x64`), the files under
`bundled/<platform>/`. An entry
without `files` credits a part linked statically into a program, or code the module downloads
at run time (the `native.json` list of `native.run` names what may run; its parts are credited
here).

**Folders.** An entry of `files` that ends in `/` lists a whole folder tree under
`bundled/<platform>/`: every file under it counts as listed (WM1036), and the folder has to be
there and hold at least one file. `text` and `offer` may point inside a listed tree. Links and
files whose names start with `.` are never packed, so they don't count either.

**A helper's program and arguments.** A helper's `entry` may be a path under
`bundled/<os>-<arch>/` with folders in it (`jre/bin/java`), never absolute, never with `..` or an
empty part. A helper's `args` is a list of at most 64 strings of 1 to 1024 characters. The host
replaces each exact token `$WITTY_BUNDLED` (the helper's bundled folder) and `$WITTY_DATA` (the
module's data folder, for a process with the `data` capability) in an argument, and expands
nothing else. The host runs the helper's program directly, so no `programs` capability is needed.
A helper's program is exempt from WM1036, like any helper's. Anything else wrong with `entry` or
`args` is WM1040.

Worked example: a Java runtime tree (generic OpenJDK) the module bundles for `linux-x64`, run by
one helper. The tree is `bundled/linux-x64/jre/` (`bin/java`, `lib/`, `legal/`…), with one
credits entry for all of it:

```json
"bundled": [{
  "name": "OpenJDK runtime",
  "version": "21.0.5",
  "license": "GPL-2.0-only WITH Classpath-exception-2.0",
  "source": "https://example.org/openjdk-21.0.5-src.tar.xz",
  "text": "bundled/linux-x64/jre/legal/java.base/LICENSE",
  "files": { "linux-x64": ["bundled/linux-x64/jre/"] }
}],
"processes": {
  "main": { "limits": { "memory": "64MB", "cpu": 0.5 } },
  "jvm": {
    "helper": true,
    "entry": "jre/bin/java",
    "args": ["-Xmx128m", "-Djava.home=$WITTY_BUNDLED/jre", "-jar", "$WITTY_BUNDLED/app.jar"],
    "limits": { "memory": "256MB", "cpu": 1 }
  }
}
```

(`app.jar` is another file of the module, listed in the same way.)

**Limits and modes.** A package holds at most 20,000 files and 4 GiB unpacked. In a package,
`bin/` files are `0755`. A file under `bundled/` is `0755` only when it is a program: it starts
with ELF (`\x7fELF`), Mach-O (`feedface`, `feedfacf`, `cafebabe` or their reversed forms), PE
(`MZ`) or `#!`; every other file is `0644`. The install keeps the modes.

**Linux.** A part linked into a static musl module program is linked at build time (its
`build.rs`); a shared library is loaded only by a helper. An LGPL part linked statically into an
AGPL module is fine, as the whole is AGPL. A module under another licence keeps LGPL parts in
shared libraries a helper loads, or offers what is needed to relink.

**Credits.** `witty pack` writes `credits.json` and `CREDITS.md` at the root of every package:
each `bundled` entry, then every crate each program built with cargo links for its target
(found with `cargo metadata`, without dev- and build-dependencies and procedural macros), each
with its licence and full licence text: the crate's own `LICENSE*`, `LICENCE*`, `COPYING*`,
`NOTICE*` or `UNLICENSE` files, or the standard SPDX text for its licence. `credits.json` is
`{"credits": 1, "entries": [{name, version, license, source, kind, text, offer?}]}`, with `kind`
`native` or `crate`; the server's module page reads it. The crate `witty-credits` does all of
this, and an app can use it from a build script or an xtask.

**`witty pack`** puts `bundled/<platform>/` only into that platform's package, never another's,
and the signature covers it as any file.

**Windows.** `witty pack` builds every Windows program, module programs and helpers alike, with
the C runtime linked in (`-C target-feature=+crt-static`, added to the `RUSTFLAGS` or
`CARGO_ENCODED_RUSTFLAGS` already set, for that build only), so it starts on a computer without
the Visual C++ Redistributable. A `.exe` or `.dll` in the package that still imports
`vcruntime*.dll` or `msvcp*.dll` is refused (WM1042), a bundled third-party DLL too: rebuild it with
the static runtime (`/MT`), or bundle that very DLL **in the same folder** as the file that imports it.
`ucrtbase.dll` and `api-ms-win-crt-*.dll` need no copy: they are part of Windows 10, the oldest Windows
a server runs on.

**What `witty check` and `witty pack` refuse:**

| Code | What |
| --- | --- |
| WM1036 | A `.dll`, `.so`, `.so.N` or `.dylib` anywhere in the package, or a file under `bundled/`, that no entry lists (a helper's own program aside); or an entry that lists a file or folder that isn't there (or holds no file) or isn't under its platform's folder |
| WM1037 | An entry without `name`, `version`, `license`, `source` or `text`, a licence that isn't SPDX, or a `text` or `offer` that isn't there |
| WM1038 | A GPL, LGPL or AGPL part with neither an https `source` nor an `offer` |
| WM1039 | A linked crate with no licence text either way |
| WM1040 | A helper with no program for a platform being packed, a bad `entry` path, bad `args` (more than 64, one empty or over 1024 characters, or on a process that isn't a helper), or an `x-witty-user-library` setting without `native.userLibrary`, without a helper, not a server string, or twice |
| WM1041 | A file whose path names `dvdcss`, `aacs` or `bdplus`, in any case: never packed, and it can't be waived |
| WM1042 | A Windows `.exe` or `.dll` that imports the Visual C++ runtime (`vcruntime*`, `msvcp*`) without that DLL in its own folder of the package |
### Writing a file beside an item: `files.writeBeside`

A module that makes a sheet, a description or a small picture for an item (a `.nfo`, a `cover.jpg`) keeps it next to the item's own files, where a person's other programs find it. It says which names it writes, and the administrator sees them at install:

```json
"permissions": [
  { "capability": "files.writeBeside", "why": "Keeps a description file next to each film.", "beside": ["*.nfo", "cover.jpg"] }
]
```

- **`beside`** has at most 16 entries: an exact file name with no separator (`cover.jpg`), or `*.` and 1 to 16 letters or digits (`*.nfo`). Names are matched without regard to ASCII case. `witty check` says WM1043 for `files.writeBeside` with no `beside`, or `beside` on another capability, and WM1044 for an entry that isn't one (`*`, `*.*`, a path, `..`, a name with `:`) or a list that is too long or names a pattern twice. The capability is medium risk.
- **`PUT /v1/items/{id}/beside/{name}`** (`writeBeside`) writes the file in the item's folder: the body is at most 8 MiB (more is 413). In Rust, `cx.host().write_beside(id, name, "application/octet-stream", bytes)`. `GET` (`readBeside`, `read_beside(id, name, HeaderMap::new())`) reads it back, with `Range`, and `DELETE` (`deleteBeside`) removes it. All three need `files.writeBeside`.
- **The name must match a pattern**, else 403 with WM2010. It must be a plain file name, else 400 with WM4034: not empty, not `.` or `..`, at most 255 bytes, no `/`, `\` or `:` and no control character.
- **A module changes only what it wrote.** It makes a file, and overwrites or deletes only a file it wrote itself, which the host records. A file of that name that it didn't write (a person's own) is 409 with WM4035, and stays as it is. `GET` reads only a file the module wrote: any other name is 404 with WM4001, whether or not a file is there, so a module learns nothing about what else the folder holds. A file that was taken away since is 404, and the next write makes it again.
- `witty-host` writes into the item's folder in its own test library, `h.item_folder(id)`, so a test sees the file and may put a file of its own there to try the 409.

### The encoders the host can open: `getEncoders`

`GET /v1/system/encoders` (capability `transcode`; `cx.host().get_encoders()`) answers `{ "encoders": [ { name, codec, api, hardware } ] }`: what the host's FFmpeg can really open, probed once, so an encoder that is built in but has no hardware is left out. `api` is `nvenc`, `qsv`, `vaapi`, `videotoolbox`, `amf`, `v4l2m2m` or `software`, and `hardware` is false only for `software`. A module that only wants a stream asks `transcode` for a profile and lets the host choose; this is for one that shows the choice, or builds its own command. `witty-host` answers `Options::encoders(vec![...])`, which is one software H.264 encoder (`libx264`) by default.

### Checks of its own: `extends.doctor`

A module that can say what is wrong with it or its surroundings (a missing disc reader, an old key database) sets `"extends": { "doctor": true }` and answers the Module API's `GET /v1/doctor` (`doctor`) with `{ "checks": [ { id, title, status, detail?, fix? } ] }`: at most 32 checks, `status` being `pass`, `warn` or `fail`, and `fix` what to do about a `warn` or `fail`. The administrator's diagnostics show them under the module. In Rust, `Module::new().doctor(|cx| async { Ok(DoctorAnswer { checks }) })`; the generated `ModuleClient::doctor()` asks. The host waits 5 seconds, and a module that can't answer in time, or answers with a problem or with more than 32 checks, shows as one failed check with the id `doctor`. `witty check` can't tell what the module will answer, so it checks only that `doctor` is a boolean and that a process is there to answer it. `witty-host`'s `h.doctor()` asks the module the same way (`Options::doctor_within` shortens the wait), and is 404 for a module that doesn't say `extends.doctor`.

### Opening an item directly: `media.read.direct`

A helper process that links a native library which opens a disc by its folder (a Blu-ray or DVD reader) can't take its bytes by `Range`. With the high-risk capability `media.read.direct`, only for a process that says `helper: true`, it asks `GET /v1/items/{id}/location` (`getItemLocation`, `cx.host().get_item_location(id)`) and gets `{ "path" }`: the absolute path of the item's file, or of its folder for a disc, to hand to the library. Any other process or module is refused with 403 and WM2003. The sandbox gives that process read-only access to the library folders when it starts ([the sandbox](SANDBOX.md#reading-an-item-directly-mediareaddirect)), so it reads what the path leads to and lists nothing outside the library folders. An administrator has to accept it, and it isn't on unless they do. Until the `helper` flag is in the manifest, `witty check` treats the capability like any other. `witty-host` answers with the item's folder in its test library.

## Shared features

A module can offer a feature through the host for other modules to use: a channel guide, a
picture-in-picture player, a credits finder. It has a declared name and version. Another module
uses it by name and version range, and never imports the offering module's code or calls its routes
directly.

```json
"provides": [ { "name": "hello.notes", "version": "1.0.0", "calls": ["count"], "label": "Notes on titles" } ],
"uses":     [ { "name": "tv.guide", "range": ">=1.0.0 <2.0.0", "optional": true } ]
```

**Offering one (`provides`)**

| Field | Required | What it is |
|---|---|---|
| `name` | yes | Dotted lower case: `tv.guide`, `player.pip`, `disc.playback`. The first part names the area, not the module, so another module can offer a replacement |
| `version` | yes | The contract's semantic version. A change that breaks callers raises the major |
| `calls` | for a service | The calls it answers. The module answers each with `Module::feature(name, call, |cx, request| async { ... })` |
| `web` | for a web part | The module's web bundle registers the feature for other bundles (`register(host)` returns `features`, and `host.features.get(name)` finds it) |
| `label` | no | What the store shows |

**Using one (`uses`)**

| Field | Required | What it is |
|---|---|---|
| `name` | yes | The feature |
| `range` | yes | The versions the module works with: one or two comparisons of full versions, `">=1.2.0 <2.0.0"` |
| `optional` | no | The module runs without it. Otherwise the server doesn't turn the module on until a module offering the feature, in range, is in use, and the store offers to add one |

**The rules the registry keeps**

- **One provider per name.** A second module offering the same name can't be turned on while the
  first is. The administrator chooses which one to keep, and the store says so.
- **Calls go through the host:** `POST /v1/features/{name}/{call}` (`callFeature`, `client.call_feature(name, call, &body)` in Rust).
  The server checks the caller lists the feature in `uses`, and that the version in use is in the
  caller's range. It then passes the call to the provider, with who is calling and the person it is
  for.
- **The provider checks the person's access with the host.** It never takes the caller's word: the
  caller is another module.
- **Asking first.** `GET /v1/features/{name}` (`getFeature`, `client.get_feature(name)`) says whether a feature is
  there, at what version and from which module. An optional feature that isn't there is
  a 404 `Problem`.
- **Everyone can see it.** Administrators see every feature in use and who offers it at
  `GET /api/v2/features`, and the store shows each module's `provides` and `uses`.

### The contract of a shared feature

`provides[].contract` names a file in the package in the form of
[`schemas/7/feature.json`](../schemas/7/feature.json) (`witty schema feature` prints it): the
feature's `name` and `version` (the same as `provides` says), its `calls` and its `events`.

```json
{
  "name": "example.echo", "version": "1.0.0",
  "calls": [ { "name": "echo", "request": { "type": "object", … }, "response": { "type": "object", … },
               "examples": [ { "request": { "text": "hi" }, "response": { "text": "hi", "length": 2 } } ] } ],
  "events": [ { "type": "echoed", "data": { … } } ]
}
```

A request and an answer are JSON Schemas, and every call has at least one example. The contract is
a file of its own so that the module that provides a feature and the modules that use it can both
copy it; a small one for tests is [`schemas/7/features/example.echo.json`](../schemas/7/features/example.echo.json).

- **`witty check`** reads the contract: its form, that each schema is a schema, that call names are
  unique, that every example fits its schemas, and that its name and version are the `provides`'
  (WM3010).
- **`witty test`** (`features.answer`) calls the module with every example's request and checks the
  answer against the call's response schema, so a module that provides a feature must answer every
  call. An example with no `as` runs with no person on the call. An example may say
  `"as": "admin"`, `"as": "adult"` or `"as": "kid"`, and then runs as that one of the three people
  `witty test` has: `admin` (an administrator), `adult` (nothing limited) and `kid` (`maxAge` 12,
  games and music in `kindsOff`, the module's parental features off), each with settings and
  storage of their own. Their ids are account numbers, as a server's are: `1001`, `1002` and `1003`. An example with `as` whose expected answer is a success is also run with
  no person, and the module has to refuse that with 401 or 403, so the allowed and the refused way
  are both tried. An example that expects a `problem` runs only as the person it names.
- **WittyHost** checks `callFeature` against it: a call the contract doesn't have is 404, a request
  that doesn't fit is 400, and an answer that doesn't fit is 502 (WM3006).

### Events of a feature

A feature's contract lists the `events` its provider sends, each with a `type` (lowercase words
joined by hyphens, such as `channels-changed`) and the JSON Schema of its `data`.

- **The provider emits the contract's `type`**, with `emitEvent` (`events.emit`): `{"type": "channels-changed", "data": {…}}`.
  It needs no `events.emit` entry in its manifest, because the contract is the declaration. The host
  checks the data against the contract. A type the contract doesn't have is refused with 400.
- **The host delivers it as `<feature>.<type>`**, such as `tv.tuner.channels-changed`, to every module
  that subscribes to that name in `events.subscribe`, and to the provider itself if it subscribes.
  A feature's name has two to four parts and a type one, so the name tells which is which. A
  module's own events are `<module>.<type>`, and the host's are in the Host API's webhooks.
- **A module subscribes only to features it uses.** `witty check` refuses a subscription to
  `<feature>.<type>` when the feature is neither in the module's `uses` nor in its `provides`
  (WM1026). Each part of an event name is lowercase letters, digits and hyphens, and starts with a
  letter. WittyHost records the event with its qualified type.

## How every app draws them

The server resolves the extension points for each person, so an app holds no code for any one
module:

- `GET /api/v2/extensions` returns the menus, actions and player controls this profile may see,
  from the modules in use and turned on. Each comes with `module`, `id`, `label`, `icon`, where it
  goes, its filters and its `run`.
- An app draws each one with its own components, the same way on every platform. It filters
  actions by the item's kind and library kind, and controls by what is playing.
- When chosen:
  - `op`: `POST /api/v2/extensions/run`, with `{module, id, item?, at?}`;
  - `page`: open the module's page;
  - `route`: go there, or hide the entry if the app can't.
- An app that doesn't know an extension point leaves it out. The server's `ext` version says which
  points there are.

## Rules every extension point follows

1. **Ids are the module's.** Every id is `<module>` or `<module>-…`, and unique within its kind of
   extension point.
2. **Words are plain text.** One line, with no hidden characters, within the stated length. They are
   shown as written, and a module translates them itself in its own `i18n`.
3. **Icons come from the host's set**, so every app draws the same picture.
4. **The person's access is the server's to check:**
   - an entry for administrators is never sent to anyone else;
   - a profile kept from the module's `feature` sees none of its entries;
   - an op is checked like the module's own route.
5. **Nothing is private.** There is no field, hook or code path for one particular module. What one
   module needs, any module can use, and it is documented here.
6. **Missing means hidden, never broken.** While a module is off or absent, everything it added
   disappears, and a module that `uses` it without `optional` is turned off with the reason.
