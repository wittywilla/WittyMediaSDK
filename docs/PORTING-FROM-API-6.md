# Porting a module from module API 6 (Go) to module API 7 (Rust)

For 0.10.0-alpha every module is rewritten in Rust on module API 7, with every feature it had. The rule is parity:
a feature may look different, but it must be there, with every option and layout it had. This guide maps each part
of an API 6 module to its API 7 counterpart. Where API 7 has no counterpart yet, it says so, and that gap is the
SDK's to close, not the module's to work around.

Start with `witty new <folder> -t service`, then move the module's code across part by part. Keep the old Go tests
as a checklist: each one becomes a Rust test, or a `witty test` case, with the same inputs and expectations.

## The manifest: `module.json` and `integration.json` → `witty.json`

| API 6 | API 7 | Notes |
|---|---|---|
| `id`, `name`, `version`, `repo`, `license`, `summary`, `status` | the same names | `status` gains `statusNote` for `experimental` and `incomplete` |
| `api: 6` | `api: "7"` | |
| `minServer`, `maxServer` | `server: ">=0.10.0-alpha <0.11.0"` | one range |
| `group` | `categories` | |
| `updates`, `stays`, `needs` | `description` (a Markdown file) | what stays with the server no longer exists: a module owns all of its feature |
| `delivery: helper` | `processes` | one entry per program. `run: on-demand` stops it when idle |
| `delivery: program` | `processes` with `run: on-demand`, or `extends.jobs` | |
| `delivery: web` | `ui.documents` (SDUI pages), or `views` (a custom view) for what SDUI can't draw | see "The web part" |
| `delivery: library` | a Rust crate | it isn't a module: its users depend on the crate |
| `entry` | `processes.<name>.entry` | |
| `webEntry`, `webStyle`, `style` | `views.<name>.root` | a static web app in an isolated frame, holding no token |
| `dataFormat`, `dataFrom` | `data.format`, `data.migrations` | |
| `permissions: ["data"]` | `{"capability": "data", "why": "…"}` | every capability needs a reason |
| `permissions: ["network"]` | `network` with `hosts`, or `any` | list every host. Discovery and UDP on the home network need `network.listen.lan`, with the `ports` it binds ([docs/SANDBOX.md](SANDBOX.md)). Native code a module downloads needs `native.run` and a signed `native.json` |
| `permissions: ["programs"]` | `programs` with the list, such as `"tool:ffmpeg"` | |
| `permissions: ["devices"]` | `devices` with the classes: `tuner`, `gpu`, `optical`, `usb:<vid>:<pid>` | |
| `requires` | `requires`, or better `uses` a shared feature | |
| `capabilities.logTopics` (`name\|label\|description`) | `declares.logTopics`: `[{ id, label, description? }]` | the strings are gone: each topic is an object |
| `capabilities.doctor` | `extends.checks` and `runCheck` | |
| `capabilities.rawExtensions` | `extends.scan.extensions` | |
| `capabilities.dockerSettings` and other settings lists | `settings` (a JSON Schema) | the host draws the form |
| `core: true` | nothing | the server's install comes with its default modules |
| `integration.host.*` | `api` | one number |
| `integration.data.store` | the `store` capability, the Host API's store | |
| `integration.data.backup` | `data.backup` and the `lifecycleBackup`/`lifecycleRestore` calls | |
| `integration.lifecycle.uninstall` | `data.uninstall` and `lifecycleUninstall` | |
| `integration.scan.libraryKinds`, `describe`, `identify`, `facet` | `extends.scan` (`identify`, `extensions`, `facets`) | |
| `integration.web.players`, `readers`, `setup` | `extends.players`, `extends.readers`, `extends.setup` | A reader whose module opens the books itself (formats, chapters, comic archives) adds `book: true` and answers `readerInfo`, `readerPage`, `readerChapter` and `readerSearch` as host routes, see "Readers" in [VIEWS.md](VIEWS.md); it reads files with `readItemFile` and `Range` |
| `integration.web.settings` | `settings` | |
| `integration.web.routes` | SDUI pages in `ui.documents`, or `views` | |
| `integration.web.takeover`, `cards`, `navFold`; `frame: fullscreen` | being settled with WittyScreens | don't port these parts until the SDK says how |
| `integration.sdui.ops` | the module's own `routes` (OpenAPI), called from SDUI by operation id | |
| `integration.network.hosts` | `network.hosts` | |

## The program

| API 6 (Go kit) | API 7 (`witty` crate) |
|---|---|
| `wittymodule.Main`, the helper protocol on standard input and output, `--wms-helper` | `witty::Module::new().run()`: HTTP on a local socket. The host starts the process |
| a helper's methods, one call at a time | `.route(...)` handlers for the module's own API, run at the same time |
| `service` package, `X-Witty-User`, `X-Witty-Admin` | every handler gets `Cx`: who is asking, their roles, and a client for the Host API acting for them |
| `WITTYMODULE_DATA`, `WITTYMODULE_WRITE` | `WITTY_DATA` with the `data` capability; folders an admin picks are settings with `"format": "folder"` and `x-witty-access` read (`files.read`) or write (`files.write`) |
| `WITTYMODULE_SETTINGS`, `settings.changed` | the Host API's settings, read when needed |
| `WITTYMODULE_LOG`, `WITTYMODULE_LOG_TOPICS` | log lines on standard error, JSON or plain; the host keeps them |
| `service.busy` | `health` answers `busy` |
| a module's own copy of server data | the Host API's library, items and people, as the person asking |
| the server's statistics routes (`/api/system/metrics*`) | the capability `stats.read` and `getStatsCatalog`, `getStatsNow`, `getStatsHistory`, `getStatsDrives`, `getStatsReport`, as the person asking. There is no stream: ask `getStatsNow` again every two seconds while someone is looking |
| the server's playout, tuner and disc streams | `transcode` takes an item (with `file` and `media` for a disc), a `playout` list, a network `stream`, or one of the module's own `route`s, with a `live` window and an `output`; the answer is a session, `DELETE /v1/transcode/{session}` ends it. The real server does the media work |
| a player's address with the server's own sign-in | a `ticket` route and `createTicket` (see [EXTENSION-POINTS.md](EXTENSION-POINTS.md)) |
| what a profile may see, from the profile | `itemsAllowed`; `listItems` and `getItem` take `detail=true` for typed details and `watchedBy` (with `history.read`) for what a person has watched |
| a module's own libraries and items in the server's database | held libraries: `createLibrary`, `putLibraryItems`, `putItemPicture`… under `library.write`; the kind's page is the module's through screens takeover |
| the items query, `Facets`, `Counts` and `CountsIn` | `listItems` with `libraryKind`, `where`, `minScore`, `sort`, `desc` and `offset`; `listFacets` counts any facet, also a module's own field |
| `Report` | `reportVersion` |
| now playing, screen time and the audit page | `startSession`, `changeSession`, `endSession` (capability `sessions`, event `session.stopped`) and `addAudit`, `listAudit` (capability `audit`) |
| a page saving a file it made (`<a download>`) | `witty.save` of the view bridge, since a view's frame can't download |
| WittyInk, the kit that handed a reader a `ReaderHost` | `sdk/ts/reader.js`: `readerHost(witty)` makes the part about the book (`key`, `book`, `pdf`, `comic`, `epub`, `saveProgress`, `report`...) from `witty.reader.*`, and WittyInk's `adaptHost(witty, host)` adds `annotations`, `settings` and `define` from the module's own routes. See [VIEWS.md](VIEWS.md#the-reader-kit). |

## The web part

API 6 web bundles ran inside the web app with the person's session. API 7 has two ways, and the first is preferred:

1. **SDUI pages** (`ui.documents`, the WittyScreens format), drawn natively by every app: web, Apple, Android and TV.
   Pages, rows, settings, menus and actions go here. A page calls the module's routes by operation id.
2. **A custom view** (`views`), for what SDUI can't draw (a game, a disc menu, a map). It runs in an isolated frame
   with no token and asks the app over the view bridge, which calls the module's own routes as the person. Give it a
   `fallback` SDUI page for Apple TV, which has no web views.

Settings move out of `sdui.json` into `settings` (a JSON Schema). A row with `scope: profile` (each person sets the
value for themselves) becomes a property with `"x-witty-scope": "person"`; a row without it stays an ordinary
property, which an admin sets for the server:

```json
"volume": { "type": "integer", "title": "Volume", "minimum": 0, "maximum": 10, "default": 5, "x-witty-scope": "person" }
```

A person's property can't be secret (`x-witty-secret` or `writeOnly`) or listed in `required` (`witty check` says so:
WM1014), and a scope other than `person` or `server` is WM1013. Where API 6 handed the module the profile's values with
every `sdui.items`, `getSettings` now has them: `person` holds what the person the call acts for has set, with
defaults, and `settings.get("volume")` of the `witty` crate gives theirs when there is a person and the server's
(or the default) when there isn't, as in a job. A person changes their own with `putMySettings` (`PUT /v1/settings/me`,
`{"values": {...}}`, a `null` puts the default back); it needs no capability, and a call that acts for nobody is
refused with WM4003.

## Release steps

Every step of the old `wittymodule` tool has a `witty` command, so a module's CI needs no Go. `witty workflows` writes the CI and release workflows that replace the generated ones (and `.gitignore` if there is none): delete the old `.github/workflows/*.yml` and `kit` files first, or run it with `--force`. [RELEASING.md](RELEASING.md) covers the `release` environment, the `WITTY_KEY` secret, withdrawing a version and catalogues.

| API 6 (`wittymodule`) | API 7 (`witty`) | Notes |
|---|---|---|
| `check` | `witty check --strict [--server <version>]` | `--server` also fails when `witty.json`'s `server` range leaves that server out |
| `pack`, `pack -prebuilt`, `pack -web` | `witty pack [--platform <list> \| --all]` | it builds each platform's programs and packs `witty.json` and the files it names into `dist/<id>-<version>-<platform>.wmod`; the web part is `views` and `ui.documents`, packed by the same command |
| `sign` | `witty pack --key <file>`, or `witty sign <package>... --key <file>` | the key is `WITTY_KEY` too |
| `keygen` | `witty keygen <file>` | the private key is a file that is never written over |
| `bump` | `witty bump [patch\|minor\|major\|<version>] [--note <text>] [--changelog <file>] [--consumer <folder>]` | changes every file that says the version, keeping its formatting, and a note goes under a new `## <version>` heading |
| `needs-bump` | `witty needs-bump` | fails when the module changed since the tag `v<version>` and the version wasn't raised; `*.md`, `docs/` and `.github/` don't count |
| `withdraw`, `restore` | `witty withdraw <version> --severity broken\|security --reason <text> --key <file>`, `witty restore <version> --key <file>` | the list is `withdrawals.json` and `withdrawals.json.sig` ([format](reference/withdrawals.md)); there is no serial any more: the signature covers the exact bytes, and `at` says when |
| `catalog-add` | `witty catalog add <package>... --catalog <file> [--base <url or folder>] [--changelog <file>]` | one package at a time, for its platform; the key that signed the first package is the module's `publisher` |
| `catalog-sign` | `witty catalog sign --catalog <file> --key <file>` | writes `<catalog>.sig` |
| `catalog-check` | `witty catalog check --catalog <file> [--pub <public key>]` | the signature is always checked; `--pub` says whose it must be ([format](reference/catalog.md)) |

The tag a release is made on is `v<version>`, as before, and `witty needs-bump` runs before it. A server reads a store
with `witty_hostkit::catalog::read_catalog`, and a module's withdrawals with `witty_hostkit::withdrawals::read_withdrawals`.

## Checking a port

- `witty check --strict` and `witty test` pass: idle near zero (a failure otherwise), and any busy warning either fixed or explained.
- Every old Go test has its Rust test, and the module's rows in the parity inventory (WittyMediaServer's
  `docs/plans/PARITY.md`) are each marked with the test that proves them.
- No `.go` file is left in the repository.
