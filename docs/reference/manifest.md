<!-- Made by witty-engine from the schemas. Don't edit it: WITTY_GEN=write cargo test -p witty-engine -->

# witty.json

The one manifest of a module package. Everything a host needs to know before it runs any of the module's code.

| Field | Type | Required | |
| --- | --- | --- | --- |
| `$schema` | string | no |  |
| `id` | string | yes | The module's stable id. Never changes once published. |
| `name` | string | yes | The name people see. |
| `version` | [semver](#semver) | yes |  |
| `publisher` | string | yes | The publisher's id in the catalogue, whose key signs the package. |
| `license` | string | yes | An SPDX license expression. |
| `repo` | string | no | owner/name on GitHub, where releases are published. |
| `homepage` | string | no |  |
| `status` | `"stable"`, `"beta"`, `"experimental"`, `"incomplete"` | yes |  |
| `statusNote` | string | no | One line on what is missing or may break. Required for experimental and incomplete. |
| `api` | string | yes | The module API minor it needs: "7" or "7.N". A host offering an older minor refuses it, and says why. |
| `server` | string | yes | The WittyMediaServer versions it runs on, as a range within the 0.10 series. |
| `summary` | string | no |  |
| `description` | [path](#path) | no | Markdown file in the package, shown on the module's page. |
| `icon` | [path](#path) | no | An SVG or PNG in the package. |
| `categories` | list of `"video"`, `"music"`, `"photos"`, `"books"`, `"games"`, `"tv"`, `"discs"`, `"tools"`, `"integrations"`, `"appearance"`, `"system"` | no |  |
| `requires` | names to [range](#range) | no | Other modules this one is built on, by id and version range. Prefer shared features (uses). |
| `permissions` | list of [permission](#permission) | no |  |
| `processes` | names to [process](#process) | no | The programs the module runs, each its own OS process speaking the Module API on a local socket. Empty for a UI-only module. |
| `routes` | [path](#path) | no | The module's own HTTP API (OpenAPI 3.1) that apps call at /api/v2/modules/&lt;id>/... |
| `ui` | object | no |  |
| `views` | names to [view](#view) | no | Custom views: static web apps run in an isolated frame. |
| `extends` | [extends](#extends) | no |  |
| `declares` | [declares](#declares) | no |  |
| `provides` | list of [provide](#provide) | no |  |
| `uses` | list of [use](#use) | no |  |
| `events` | [events](#events) | no |  |
| `data` | [data](#data) | no |  |
| `settings` | [path](#path) | no | Settings and secrets an admin sets, as a JSON Schema in the package. The host draws the form and stores the values. |
| `settingsPages` | list of object | no | Pages the server draws the module's settings on, in order, at most 4. A settings property says which with x-witty-page; one without goes on the first page. The server draws them; the module only says what is on each. |
| `native` | [path](#path) | no | The module's list of native files it may run, in the package: a JSON list of {name, sha256, os, arch, kind, size} (schemas/7/native.json), at most 4096. The module downloads such files itself and asks the host to verify them against this list (verifyNative); only a file that matches is made runnable. Needs the capability native.run. |
| `locales` | [path](#path) | no | Folder of &lt;lang>.json string tables. |
| `build` | [build](#build) | no |  |

In `ui`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `documents` | list of [glob](#glob) | no | SDUI documents (glob patterns), checked against https://schemas.wittymediaserver.com/sdui/9/module-ui.json. |

In `settingsPages`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `id` | [localId](#localid) | yes |  |
| `title` | [label](#label) | yes |  |
| `after` | string | no | The id of one of the server's own settings pages or sections this page comes after. |
| `keywords` | list of string | no | Words the server's settings search finds the page by: at most 16, each a short word. |
| `notes` | list of object | no | Notes drawn at the top of the page, at most 4. |

In `notes`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `label` | [label](#label) | yes |  |
| `text` | string | yes |  |

## semver

Semantic version; a pre-release names the channel (alpha or beta).

A value of the type: string, matching `^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-(alpha|beta)(\.[0-9]+)?)?$`.

## range

A version range: ">=1.2.0 <2.0.0", "^1.2.0", "~1.2.0" or an exact version.

A value of the type: string, matching `^(\^|~)?[0-9]+\.[0-9]+\.[0-9]+(-[a-z0-9.]+)?$|^>=?[0-9]+\.[0-9]+\.[0-9]+(-[a-z0-9.]+)?( <=?[0-9]+\.[0-9]+\.[0-9]+(-[a-z0-9.]+)?)?$`.

## path

A file or folder in the package, relative, with forward slashes, never leaving the package.

A value of the type: string, matching `^[A-Za-z0-9_-][A-Za-z0-9._/-]{0,199}$`.

## glob

A value of the type: string, matching `^[A-Za-z0-9_*-][A-Za-z0-9._/*-]{0,199}$`.

## duration

A value of the type: string, matching `^[0-9]+(ms|s|m|h)$`.

## size

A value of the type: string, matching `^[0-9]+(B|KB|MB|GB)$`.

## localId

A value of the type: string, matching `^[a-z][a-z0-9-]{0,63}$`.

## operationId

An operationId in the module's own routes document.

A value of the type: string, matching `^[a-zA-Z][a-zA-Z0-9_.]{0,63}$`.

## icon

A name from the host's icon set, drawn the same in every app.

A value of the type: string, matching `^[a-z][a-z0-9-]{0,39}$`.

## label

A value of the type: string.

## permission

| Field | Type | Required | |
| --- | --- | --- | --- |
| `capability` | [name](#name) | yes |  |
| `why` | string | yes | Why the module needs it, in plain words, shown at consent. |
| `optional` | boolean | no | The module works without it; the admin may refuse it and still install. |
| `hosts` | list of string | no | For network: every host name reached. *.example.com allows its subdomains. |
| `any` | `true` | no | For network: any host. Shown in red at consent. |
| `programs` | list of string | no | For programs: the programs it starts, from the host's tools ("tool:ffmpeg") or in the package (a path). |
| `libraries` | list of string | no | For libraries: the shared libraries it may load from the system's library folders, by the name people know it by ("libbluray"): no extension and no path. |
| `devices` | list of string | no | For devices: device classes. |
| `features` | list of [featureName](#featurename) | no | For features.provide and features.use: the feature names. |
| `ports` | list of object | no | For network.listen.lan, and for network with any: the ports the module may bind on the home network, as ranges, each with the reason an administrator reads. At most 4 ranges and 1024 ports in all. A server's administrator may move a range, so the module reads the ports it was given from the grants (GET /v1/grants). The sandbox lets the module bind exactly these, and no other port. |

In `ports`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `protocol` | `"udp"`, `"tcp"` | yes |  |
| `from` | integer | yes |  |
| `to` | integer | yes |  |
| `why` | string | yes | What the ports are for, in plain words, shown at consent. |

## process

| Field | Type | Required | |
| --- | --- | --- | --- |
| `run` | `"always"`, `"on-demand"` | no | always: started with the host. on-demand: started by the first call, stopped when idle. |
| `entry` | [path](#path) | no | The program, relative to the package's bin/&lt;os>-&lt;arch>/ (without .exe). Defaults to the process's name. |
| `idleStop` | [duration](#duration) | no |  |
| `startTimeout` | [duration](#duration) | no |  |
| `permissions` | list of [name](#name) | no | Capabilities this process gets, a subset of the module's. Defaults to all of them. A parser of untrusted files should list none. |
| `optIn` | [name](#name) | no | The name of one of the module's optional permissions. This process runs only when an administrator has granted that permission. The host never starts it otherwise, and the low-end budget doesn't count it. |
| `limits` | object | yes | What the process may use. A host measures it and holds it to this, with everything it starts. |

In `limits`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `memory` | [size](#size) | yes | The most memory it may hold. A process that goes over is ended. |
| `cpu` | number | yes | The share of one core it may use for a minute or longer, 0.05 to 64. A process that goes over only gets what nothing else wants. |
| `processes` | integer | no |  |
| `files` | integer | no |  |
| `disk` | [size](#size) | no | Quota of the module's data folder. |
| `reason` | string | no | Why the process needs this much while it works (converting a large book, say), shown to administrators. A process with a reason isn't counted in the module's low-end total; its memory limit still holds it, and with nothing to do it must still use next to nothing. |

## view

| Field | Type | Required | |
| --- | --- | --- | --- |
| `root` | [path](#path) | yes | Folder holding index.html. |
| `title` | [label](#label) | no |  |
| `fallback` | [localId](#localid) or `false` | no | The SDUI page shown where web pages can't be, as on Apple TV, or false when the view is missing there. |
| `features` | list of `"fullscreen"`, `"pointer-lock"`, `"gamepad"`, `"autoplay"`, `"clipboard-write"` | no | Frame features asked for. |
| `images` | list of string | no | Outside hosts the view may load pictures from, such as the tile servers of a map: origins only, https://host or https://host:port, at most 8. They are added to the view's img-src and to nothing else. They let the person's browser reach outside, so an administrator is shown them with the module's permissions when it is installed. |
| `display` | `"page"`, `"dialog"` | no | How the app shows the view: page (the default) takes the screen; dialog opens over what the person was doing, which is what a view that gives something needs. |
| `gives` | `"folders"` | no | What a dialog gives to whoever opened it, as the result of close in the view bridge. folders: {"folders": [whole paths]}, a choice of the server's folders; the server's Browse folders button opens the module that gives it. Only a view with display dialog may give. |

## run

What happens when a person picks an entry: a call to one of the module's operations, an SDUI page, or a view.

| Field | Type | Required | |
| --- | --- | --- | --- |
| `call` | [operationId](#operationid) | no |  |
| `page` | [localId](#localid) | no |  |
| `view` | [localId](#localid) | no |  |

## contribution

| Field | Type | Required | |
| --- | --- | --- | --- |
| `id` | [localId](#localid) | yes |  |
| `label` | [label](#label) | yes |  |
| `icon` | [icon](#icon) | no |  |
| `admin` | boolean | no | Only administrators see it. |
| `run` | [run](#run) | yes |  |

## extends

| Field | Type | Required | |
| --- | --- | --- | --- |
| `menus` | list of anything | no |  |
| `actions` | list of anything | no |  |
| `playerControls` | list of anything | no |  |
| `jobs` | list of object | no |  |
| `scan` | object | no |  |
| `checks` | list of object | no | Questions an administrator's diagnostics ask the module, such as whether its sources answer. |
| `diagnose` | object | no | Folders or files an administrator may have the module look at and report on, such as a disc copied to a folder or a disc image: the server offers it in its diagnostics for each kind, makes a task, and sends POST /v1/diagnose of the module API (Module::diagnose). The module needs the capability diagnose, which gives read-only access to the path picked for that task only, and subscribes to task.cancelled to stop when the administrator cancels. |
| `players` | list of object | no |  |
| `readers` | list of object | no |  |
| `setup` | list of object | no |  |
| `visualizer` | object | no | Files for the apps' visualizer, in the package: each is a file or a folder. The host serves them to apps as module assets, so the visualizer lists the effects, library, transitions and palettes the module brings, and applies its flash guard. |

In `menus`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `menu` | `"account"`, `"add"`, `"admin"` | yes |  |

In `actions`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `on` | `"item"`, `"library"` | yes |  |
| `mediaKinds` | list of string | no |  |
| `libraryKinds` | list of string | no |  |
| `confirm` | string | no | A question asked before it runs. |

In `playerControls`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `place` | `"bar"`, `"menu"` | yes |  |
| `mediaKinds` | list of string | no |  |

In `jobs`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `id` | [localId](#localid) | yes |  |
| `label` | [label](#label) | yes |  |
| `process` | string | yes | The process that runs it. |
| `every` | [duration](#duration) | no |  |
| `at` | string | no | A time of day, HH:MM, in the server's zone. |
| `atStart` | boolean | no |  |
| `timeout` | [duration](#duration) | no |  |
| `byHand` | boolean | no | An admin may run it from Tasks. |

In `scan`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `libraryKinds` | list of string | yes |  |
| `process` | string | yes |  |
| `describe` | boolean | no |  |
| `identify` | boolean | no | The host sends files to scanIdentify during a scan. Without it, only describe is used, for files the host itself claims. |
| `batch` | boolean | no | The host sends the files of a folder in one scanIdentifyBatch call, 1 to 512 at a time, in place of one scanIdentify call for each. The module answers each file, in the same order. Needs identify. |
| `extensions` | list of string | no | File name endings, lower case, that the module recognises beyond the host's own. The host sends only files with these endings, or of the library kinds listed, to scanIdentify. |
| `hashes` | list of `"crc32"`, `"md5"`, `"sha1"` | no | Hashes of each file the host sends to scanIdentify, in Identify.hashes, in lower case hex: crc32, md5 and sha1, one to three of them, once each. The host reads the file once and caches them by path, size and modified time. Needs identify. |
| `facets` | list of object | no | Ways to group and filter the library. Each id is a key the module fills in Described.fields, for example a games library by console. |

In `facets`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `id` | [localId](#localid) | yes |  |
| `label` | [label](#label) | yes |  |

In `checks`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `id` | [localId](#localid) | yes |  |
| `label` | [label](#label) | yes |  |
| `process` | string | yes | The process that answers it. |

In `diagnose`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `process` | string | no | The process that answers it; the main one when left out. |
| `kinds` | list of object | yes | What may be picked, 1 to 32 kinds, each named once. |
| `options` | string | no | A JSON Schema file of the choices an administrator makes for a diagnose, in the form of the settings schema: an object with properties. They come in DiagnoseRequest.options. |

In `kinds`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `name` | [localId](#localid) | yes |  |
| `title` | [label](#label) | yes |  |
| `markers` | list of string | no | Names of folders or files, such as VIDEO_TS or BDMV, at least one of which a picked folder has directly inside it to be this kind. Plain names: no / or \, not . or .. |
| `extensions` | list of string | no | File name endings of a picked file of this kind, such as .iso: a dot and 1 to 10 lower case letters or digits. |

In `players`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `mediaKinds` | list of string | yes |  |
| `view` | [localId](#localid) | yes |  |
| `stream` | [operationId](#operationid) | no | The operationId of a GET route of the module that streams the item the person chose: it takes `item` (as a query parameter or in its path) and a Range, as a file does. The app's own player plays it, so playback goes on when the view closes; the view is the player's screen while it is open, and witty.play(item) hands the item over to it. The route's x-witty-auth is user or ticket. |

In `readers`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `formats` | list of string | yes |  |
| `view` | [localId](#localid) | yes |  |

In `setup`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `id` | [localId](#localid) | yes |  |
| `label` | [label](#label) | yes |  |
| `run` | [run](#run) | yes |  |
| `after` | [localId](#localid) | no | The id of another setup step this one comes after. A step with no after goes where it is listed. An unknown id, or the step's own, is refused by witty check. |
| `version` | integer | no | A whole number from 1. When the module raises it, every administrator is shown the step again, even one who finished it. |
| `later` | string | no | What an administrator is told when they skip the step for now, at most 80 characters (for example where to find it again). |

In `visualizer`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `effects` | [path](#path) | no |  |
| `library` | [path](#path) | no | The shader library: a file, or a folder with one file per shading language (`lib.wgsl`, `lib.glsl`); an app takes the one for its renderer by its extension. |
| `transitions` | [path](#path) | no |  |
| `palettes` | [path](#path) | no |  |
| `guard` | [path](#path) | no | The flash guard: a JSON file with the photosensitivity limits every app must apply to this module's effects (how often and how much the picture may flash). An app that can't apply it doesn't show the effects. |

## declares

Facts the host reads without running anything: they replace the server's static lists.

| Field | Type | Required | |
| --- | --- | --- | --- |
| `libraryKinds` | list of object | no |  |
| `mediaKinds` | list of object | no |  |
| `parental` | list of object | no | Switches a profile's limits get, each hiding this module's parts when off. |
| `logTopics` | list of object | no | The log topics the module writes, each with the label an administrator's log filter shows. |
| `notifyKinds` | list of object | no |  |
| `flags` | list of [localId](#localid) | no | Capability flags apps read (GET /api/capabilities), named &lt;module>.&lt;flag>. |

In `libraryKinds`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `id` | string | yes |  |
| `label` | [label](#label) | yes |  |
| `icon` | [icon](#icon) | no |  |

In `mediaKinds`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `id` | string | yes |  |
| `label` | [label](#label) | yes |  |

In `parental`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `id` | [localId](#localid) | yes |  |
| `label` | [label](#label) | yes |  |

In `logTopics`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `id` | [localId](#localid) | yes |  |
| `label` | [label](#label) | yes |  |
| `description` | string | no |  |

In `notifyKinds`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `id` | [localId](#localid) | yes |  |
| `label` | [label](#label) | yes |  |

## featureName

A value of the type: string, matching `^[a-z][a-z0-9]*(\.[a-z][a-z0-9]*){1,3}$`.

## provide

| Field | Type | Required | |
| --- | --- | --- | --- |
| `name` | [featureName](#featurename) | yes |  |
| `version` | [semver](#semver) | yes |  |
| `contract` | [path](#path) | yes | The feature's contract in the package, in the form of feature.json: its calls with the JSON Schema of each request and answer, with examples, and its events. The module must answer every call. |
| `process` | string | no |  |
| `label` | [label](#label) | no |  |

## use

| Field | Type | Required | |
| --- | --- | --- | --- |
| `name` | [featureName](#featurename) | yes |  |
| `range` | [range](#range) | yes |  |
| `optional` | boolean | no |  |

## eventType

An event's type: dotted words, where a word after the first may have hyphens, as a shared feature's event does (example.weather.rain-started).

A value of the type: string, matching `^[a-z][a-z0-9-]*(\.[a-z][a-z0-9-]*){1,4}$`.

## events

| Field | Type | Required | |
| --- | --- | --- | --- |
| `subscribe` | list of [eventType](#eventtype) or object | no |  |
| `emit` | list of object | no |  |

In `emit`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `type` | [localId](#localid) | yes |  |
| `schema` | [path](#path) | yes |  |

## data

| Field | Type | Required | |
| --- | --- | --- | --- |
| `format` | integer | no | The shape of the data this version keeps. Raised on every migration. |
| `migrations` | string | no | Process that runs migrations. Required when format > 1. |
| `backup` | `"settings"`, `"library"`, `"saves"`, `"none"` | no |  |
| `export` | boolean | no |  |
| `uninstall` | `"ask"`, `"keep"`, `"remove"` | no |  |
| `personal` | boolean | no | It keeps data about people, so it must handle user.deleted. |

## build

How witty build makes each process. The SDK knows Rust; command runs anything else.

A value of the type: object.
