<!-- Made by witty-engine from the schemas. Don't edit it: WITTY_GEN=write cargo test -p witty-engine -->

# witty.json

The one manifest of a module package. Everything a host needs to know before it runs any of the module's code.

| Field | Type | Required | |
| --- | --- | --- | --- |
| `$schema` | string | no |  |
| `id` | string | yes | The module's stable id. Never changes once published. |
| `name` | string | yes | The name people see. |
| `version` | [release](#release) | yes | In a module's source it is a number. A testing or nightly package has a date, which `witty pack --channel` writes into the package, with its line. |
| `line` | [line](#line) | no | The release a testing or nightly build leads to, as `X.Y`. A version that is a date needs it, and ranges are checked against it. A numbered version never has one, as it says so itself. `witty pack --channel` writes it. |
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
| `icon` | [path](#path) | no | An SVG or PNG in the package, at most 1 MB. |
| `screenshots` | list of [path](#path) | no | Pictures of the module a store shows, in this order: PNG, JPEG or WebP files in the package, each at most 4 MB and 8192 pixels a side. |
| `categories` | list of `"video"`, `"music"`, `"photos"`, `"books"`, `"games"`, `"tv"`, `"discs"`, `"tools"`, `"integrations"`, `"appearance"`, `"system"` | no |  |
| `requires` | names to [range](#range) | no | Other modules this one is built on, by id and version range. Prefer shared features (uses). |
| `permissions` | list of [permission](#permission) | no |  |
| `processes` | names to [process](#process) | no | The programs the module runs, each its own OS process speaking the Module API on a local socket. Empty for a UI-only module. |
| `routes` | [path](#path) | no | The module's own HTTP API (OpenAPI 3.1) that apps call at /api/v2/modules/&lt;id>/... |
| `ui` | object | no |  |
| `views` | names to [view](#view) | no | Custom views: static web apps run in an isolated frame. |
| `extends` | [extends](#extends) | no |  |
| `declares` | [declares](#declares) | no |  |
| `launches` | list of object | no | The installed apps a launch action of the module may open. An administrator is shown each with its why. A launch of any other package is taken out before an app sees it. |
| `provides` | list of [provide](#provide) | no |  |
| `uses` | list of [use](#use) | no |  |
| `events` | [events](#events) | no |  |
| `data` | [data](#data) | no |  |
| `settings` | [path](#path) | no | Settings and secrets an admin sets, as a JSON Schema in the package. The host draws the form and stores the values. |
| `settingsPages` | list of object | no | Pages the server draws the module's settings on, in order, at most 4. A settings property says which with x-witty-page; one without goes on the first page. The server draws them; the module only says what is on each. |
| `native` | [path](#path) | no | The module's list of native files it may run, in the package: a JSON list of {name, sha256, os, arch, kind, size} (schemas/7/native.json), at most 4096. The module downloads such files itself and asks the host to verify them against this list (verifyNative); only a file that matches is made runnable. Needs the capability native.run. |
| `rooms` | names to [room](#room) | no | The programs the module has the host start in a closed room (startRoom), by name: one that works on files nobody can vouch for, such as a decoder or an emulator. A room has no network, no sound, no input devices and no files but those a start names; everything else goes over its channel. Needs the capability rooms.run. |
| `libraryFiles` | object | no | What the module may write into a library's folder with putLibraryFile (capability library.files.write). |
| `bundled` | list of [bundled](#bundled) | no | The native parts the package bundles or the module links, each credited in the package's CREDITS.md and credits.json, and each with its licence text. An entry without files is a part linked into a program, or one the module downloads; one with files lists them per platform, under bundled/&lt;os>-&lt;arch>/. Only the module's helper processes (helper: true) reach them. |
| `locales` | [path](#path) | no | Folder of &lt;lang>.json string tables. |
| `build` | [build](#build) | no |  |

In `ui`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `documents` | list of [glob](#glob) | no | SDUI documents (glob patterns), checked against https://schemas.wittymediaserver.com/sdui/9/module-ui.json. |

In `launches`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `android` | string | yes | The app's package on Android and Android TV. |
| `why` | string | yes | What the module opens it for, as an administrator reads it. |

In `settingsPages`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `id` | [localId](#localid) | yes |  |
| `title` | [label](#label) | yes |  |
| `admin` | boolean | no | Only administrators see the page. |
| `launch` | [localId](#localid) | no | A page of the module's screens file that choosing this entry opens, in place of drawing settings. |
| `hidden` | boolean | no | Takes the server's own section with this page's id out of the settings menu; its address opens launch instead. |
| `after` | string | no | The id of one of the server's own settings pages or sections this page comes after. |
| `keywords` | list of string | no | Words the server's settings search finds the page by: at most 16, each a short word. |
| `notes` | list of object | no | Notes drawn at the top of the page, at most 4. |
| `parental` | [localId](#localid) | no | A switch of declares.parental. While it is off for a person, the page isn't there. |

In `notes`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `label` | [label](#label) | yes |  |
| `text` | string | yes |  |

In `libraryFiles`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `maxBytes` | integer | no | The most bytes one file may be. Without it 4 GiB (4294967296); at most 64 GiB (68719476736). The host refuses a longer file, by its Content-Length, before it reads any of it. |

## semver

Semantic version, perhaps an alpha or beta one.

A value of the type: string, matching `^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-(alpha|beta)(\.(0|[1-9][0-9]*))?)?$`.

## release

A version, which says its channel: `1.2.3` is stable, `1.2.3-alpha` or `1.2.3-alpha.2` alpha, and `1.2.3-beta` or `1.2.3-beta.2` beta. A build that is work in progress has its date in UTC and which build of that day it is: `2026.12.22-testing.1` or `2026.12.22-nightly.1`. A date is never compared with a number.

A value of the type: string, matching `^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-(alpha|beta)(\.(0|[1-9][0-9]*))?)?$|^[1-9][0-9]{3}\.([1-9]|1[0-2])\.([1-9]|[12][0-9]|3[01])-(testing|nightly)\.[1-9][0-9]*$`.

## line

A release line, `X.Y`: every version `X.Y.*`, with its pre-releases.

A value of the type: string, matching `^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$`.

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
| `programs` | list of string | no | For programs: the programs it starts. One of the host's tools ("tool:ffmpeg"); one of the module's own processes by its name, to start that program again as a child; or another program of the package by its name, which witty builds as it does a process (a cargo binary of that name, or build), or which is there under bundled/&lt;os>-&lt;arch>/. listTools gives where each is. |
| `programLimits` | names to object | no | For programs: what one run of a program may use, by its name in programs. A program with limits here is measured and held to them by itself, with what it starts, and isn't counted in the limits of the process that started it: over its memory, only that run is ended (WM5012), and the process that started it sees it end. A program without them counts as its process. |
| `devices` | list of string | no | For devices: device classes. |
| `images` | list of string | no | For containers: every image it runs, each with a tag that isn't latest, or a digest, so it can't change unseen (WM1092). Shown at consent. |
| `engines` | list of `"docker"`, `"podman"` | no | For containers: the engines it works with. Either of them without it. |
| `features` | list of [featureName](#featurename) | no | For features.provide and features.use: the feature names. |
| `ports` | list of object | no | For network.listen.lan, and for network with any: the ports the module may bind on the home network, as ranges, each with the reason an administrator reads. At most 4 ranges and 1024 ports in all. A server's administrator may move a range, so the module reads the ports it was given from the grants (GET /v1/grants). The sandbox lets the module bind exactly these, and no other port. |
| `beside` | list of string | no | For files.writeBeside: the names it may write beside an item, at most 16: an exact name with no separator (cover.jpg) or *. and 1 to 16 letters or digits (*.nfo). A name is matched without regard to ASCII case. Shown at consent. witty check says WM1043 for files.writeBeside with no list or a list on another capability, and WM1044 for an entry that isn't one. |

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
| `entry` | string | no | The program, relative to the package's bin/&lt;os>-&lt;arch>/, or bundled/&lt;os>-&lt;arch>/ for a helper (without .exe). A helper's may have folders in it, such as jre/bin/java. Never absolute, never with .. or an empty part (WM1040). Defaults to the process's name. |
| `args` | list of string | no | A helper's arguments: at most 64, each 1 to 1024 characters (WM1040). The host replaces each exact token $WITTY_BUNDLED and $WITTY_DATA in an argument with the helper's bundled folder and the module's data folder, and expands nothing else. The host runs the helper's program directly, so no programs capability is needed. |
| `helper` | boolean | no | A helper: a program built with the system's C library (glibc on Linux) that may load the module's bundled libraries and the library an administrator supplies (native.userLibrary). It is packed under bundled/&lt;os>-&lt;arch>/, gets WITTY_BUNDLED, and is reached over sockets between the module's processes. The module's other programs never load native libraries. |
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
| `features` | list of `"fullscreen"`, `"pointer-lock"`, `"gamepad"`, `"autoplay"`, `"clipboard-write"`, `"motion"` | no | Frame features asked for. motion is the device's movement (accelerometer and gyroscope), such as a phone tilted in a game. |
| `images` | list of string | no | Outside hosts the view may load pictures from, such as the tile servers of a map: origins only, https://host or https://host:port, at most 8. They are added to the view's img-src and to nothing else. They let the person's browser reach outside, so an administrator is shown them with the module's permissions when it is installed. |
| `display` | `"page"`, `"dialog"` | no | How the app shows the view: page (the default) takes the screen; dialog opens over what the person was doing, which is what a view that gives something needs. |
| `gives` | `"folders"` | no | What a dialog gives to whoever opened it, as the result of close in the view bridge. folders: {"folders": [whole paths]}, a choice of the server's folders; the server's Browse folders button opens the module that gives it. Only a view with display dialog may give. |
| `imageSettings` | list of string | no | Server settings (strings of format uri, not secret, in settings.json) whose address the view may also load pictures from, at most 4: a map whose tile server the owner chooses. Only the origin of the address is allowed, only https, and never one in the home network or on the server itself: a host refuses to save another (WM4057). Only an administrator can change such a setting; the module itself can't. |
| `parental` | [localId](#localid) | no | A switch of declares.parental. While it is off for a person, the view is in no list, asking for it answers as for one that doesn't exist, and no address of it is signed or served. |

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
| `doctor` | boolean | no | The module answers GET /v1/doctor with checks of its own, which the diagnostics show under it. |

In `menus`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `menu` | `"account"`, `"add"`, `"admin"` | yes |  |
| `kinds` | list of string | no | The library or media kinds the entry is for. It isn't offered to a person whose profile has all of them off, what only such entries open or call is refused for them too, and a player or reader competes only for these kinds. |
| `parental` | [localId](#localid) | no | A switch of declares.parental. While it is off for a person, the entry isn't there. An entry that opens or calls something guarded is guarded with it. |

In `actions`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `on` | `"item"`, `"library"` | yes |  |
| `mediaKinds` | list of string | no |  |
| `libraryKinds` | list of string | no |  |
| `confirm` | string | no | A question asked before it runs. |
| `kinds` | list of string | no | The library or media kinds the entry is for. It isn't offered to a person whose profile has all of them off, what only such entries open or call is refused for them too, and a player or reader competes only for these kinds. |
| `parental` | [localId](#localid) | no | A switch of declares.parental. While it is off for a person, the entry isn't there. An entry that opens or calls something guarded is guarded with it. |

In `playerControls`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `place` | `"bar"`, `"menu"` | yes |  |
| `mediaKinds` | list of string | no |  |
| `parental` | [localId](#localid) | no | A switch of declares.parental. While it is off for a person, the entry isn't there. An entry that opens or calls something guarded is guarded with it. |

In `jobs`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `id` | [localId](#localid) | yes |  |
| `label` | [label](#label) | yes |  |
| `process` | string | yes | The process that runs it. |
| `every` | [duration](#duration) | no |  |
| `after` | [duration](#duration) | no | How long after the module starts the job first runs, at most 24h (such as 90s, 10m or 2h). On its own the job runs once, each time the module starts; with every it goes on every that often after the first run. |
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
| `itemKinds` | list of `"movie"`, `"show"`, `"season"`, `"episode"`, `"video"`, `"extra"`, `"artist"`, `"album"`, `"track"` | no | The server's own kinds that the module may give an item with updateItem, such as show for what looked like a film. |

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
| `view` | [localId](#localid) | no |  |
| `stream` | [operationId](#operationid) | no | The operationId of a GET route of the module that streams the item the person chose: it takes `item` (as a query parameter or in its path) and a Range, as a file does. The app's own player plays it, so playback goes on when the view closes; the view, if there is one, is the player's screen while it is open, and witty.play(item) hands the item over to it. The route's x-witty-auth is user or ticket. |
| `open` | boolean | no | The host asks the module what to play (playOpen): the stream, its title and picture, whether it is live, and what comes next. For items of mediaKinds, and for the module's own keys such as a radio station. It needs no view, and isn't given together with stream. |
| `kinds` | list of string | no | The library or media kinds the entry is for. It isn't offered to a person whose profile has all of them off, what only such entries open or call is refused for them too, and a player or reader competes only for these kinds. |
| `parental` | [localId](#localid) | no | A switch of declares.parental. While it is off for a person, nothing plays or opens through this entry. |

In `readers`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `formats` | list of string | yes |  |
| `view` | [localId](#localid) | yes |  |
| `book` | boolean | no | The module takes books apart for the reader bridge: the host asks it for the item's info, pages, chapters and search, and the view only draws them. Needs the routes readerInfo (GET /reader/{item}/info), readerPage (GET /reader/{item}/pages/{n}), readerChapter (GET /reader/{item}/chapter, query path) and readerSearch (GET /reader/{item}/search, query q), each with x-witty-auth host. |
| `kinds` | list of string | no | The library or media kinds the entry is for. It isn't offered to a person whose profile has all of them off, what only such entries open or call is refused for them too, and a player or reader competes only for these kinds. |
| `parental` | [localId](#localid) | no | A switch of declares.parental. While it is off for a person, nothing plays or opens through this entry. |

In `setup`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `id` | [localId](#localid) | yes |  |
| `label` | [label](#label) | yes |  |
| `run` | [run](#run) | yes |  |
| `after` | [localId](#localid) | no | The id of another setup step, or of one of the server's own (modules, libraries, details, people, remote, ready), this one comes after. A step with neither after nor before goes where it is listed. An unknown id, the step's own, or after and before together are refused by witty check. |
| `before` | [localId](#localid) | no | Like after, but the step comes before it. A step has one of the two. |
| `libraryKinds` | list of string | no | Shown only when a library of one of these kinds exists or is being added. Without it, always. |
| `saves` | list of string | no | The settings of this module the step may change, by the name of their property in the settings schema. |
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
| `parental` | [localId](#localid) | no | A switch of declares.parental. While it is off for a person, these files are in no visualizer of theirs. |

## declares

Facts the host reads without running anything: they replace the server's static lists.

| Field | Type | Required | |
| --- | --- | --- | --- |
| `libraryKinds` | list of object | no |  |
| `mediaKinds` | list of object | no |  |
| `parental` | list of object | no | Switches a profile's limits get, each hiding what says parental (or x-witty-parental on a route) with its id. The host refuses before the module is asked. A call with no person (a job, an event) isn't guarded. An older host that doesn't know parental can't guard anything, so keep the module's own check for what matters. |
| `logTopics` | list of object | no | The log topics the module writes, each with the label an administrator's log filter shows. Each is off until an administrator turns it on, and the module is told which are on (logTopics when a process starts, then setLogTopics). A log line, one JSON object on standard error with level and message, names its topic in topic; one that isn't listed here is a field like any other. |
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
| `migratesFrom` | integer | no | The oldest format the migrations can bring up to this one. 1, so every earlier one, without it. |
| `migrations` | string | no | Process that runs migrations. Required when format > 1. |
| `backup` | `"settings"`, `"library"`, `"saves"`, `"none"` | no | What of the module's data a backup keeps. settings: only what the host keeps for it. library and saves: also the data folder (db/, files/ and what lifecycleBackup adds), counted with the library or with people's saves. none: nothing, and no backup call is sent. The cache is never kept. Without it, the data folder is kept too. |
| `export` | boolean | no | The module can give its data as a zip (lifecycleExport). |
| `uninstall` | `"ask"`, `"keep"`, `"remove"` | no | What becomes of the data when the module is removed: ask the administrator, keep it, or remove it. |
| `personal` | boolean | no | It keeps data about people, so it must handle user.deleted. |

## build

How witty build makes each process. The SDK knows Rust; command runs anything else.

A value of the type: object.

## bundled

A bundled native part. witty check says what is missing (WM1036 to WM1038), so the schema requires nothing.

| Field | Type | Required | |
| --- | --- | --- | --- |
| `name` | string | no | Its name, as its makers call it. |
| `version` | string | no | Its exact version. |
| `license` | string | no | Its licence, an SPDX expression. |
| `source` | string | no | Where the source of this very version is: an https address with the version in it. A GPL or LGPL part needs it, or an offer (WM1038). |
| `text` | [path](#path) | no | The full text of its licence, in the package. |
| `offer` | [path](#path) | no | A written offer of its source, in the package, for a GPL or LGPL part whose source isn't at an https address. |
| `files` | names to list of [path](#path) | no | Its files, for each platform it is built for, each under bundled/&lt;os>-&lt;arch>/. An entry that ends in / lists the whole folder tree under it, which has to hold a file. witty pack puts only a platform's own into its package. |

## room

| Field | Type | Required | |
| --- | --- | --- | --- |
| `program` | object or object | yes | The program: one of the package's, or a file of native.json (of kind program), which also needs native.run. |
| `atOnce` | integer | no | How many of these rooms may run at once. Without it, one. |
| `memoryMb` | integer | yes | The most memory a start may ask for, in MB (1048576 bytes), for all the room's programs together. It also counts against the module's own. |
| `seconds` | integer | yes | The longest a start may ask for. The host ends the room then. |
| `cpu` | number | no | The cores it may keep busy for a minute, 0.05 to 64. The host ends one that had more. Without it, 8, and never all of the computer's. |
| `threads` | integer | no | The most threads all its programs may have together. The host ends one that has more. Without it, 512. |
| `gpu` | boolean | no | A start may ask for the graphics card. |
| `jit` | boolean | no | A start may ask to write code and run it, as an emulator that translates does. |
| `sharedMemory` | boolean | no | A start may ask for named shared memory, private to the room and counted as its memory. |
| `why` | string | yes | What it is for, in one sentence. An administrator reads it with the limits. |
