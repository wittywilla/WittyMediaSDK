# Custom views

A view is a static web app in `views.<name>.root`, run by the app in a sandboxed frame with an opaque origin and no token. It can't reach the network, the app around it or the module's routes itself: it asks over the view bridge (`sdk/ts/bridge.js`, copied into a new view as `web/witty.js`; the messages are `schemas/7/view-bridge.json`), and the host makes the call as the person looking.

```js
import { connect } from './witty.js'
const witty = await connect()
```

| Method | What it does |
| --- | --- |
| `witty.hello` | Who is looking (`person`: `{ id, name, profile?, admin }`), what it runs on (`device`, below), the theme, the language and what opened the view. `app` is the module's id when it runs as an app of its own, without a server; on a server it isn't there. |
| `witty.params` | What the page that placed the view gave it, from `hello`: an object of at most 16 KB, `{}` when nothing was given. |
| `witty.call(operation, { path, query, body })` | Calls one of the module's own routes, as the person. Answers JSON, or an `ArrayBuffer` for a route that answers an image, audio, video or `application/octet-stream`; see "Bytes in an answer". |
| `witty.navigate({ view \| page, params? })` | Opens another view of the module, or a page of the app, below. |
| `witty.play({ item \| key \| stream, at?, mini? })` | Hands playback to the app's own player, below. |
| `witty.cast({ item?, key?, view?, params? })` | Opens the host's device picker, below. |
| `witty.share({ item \| items, title? })` | Opens the app's own share dialog, below. |
| `witty.notify(text, tone)` | Shows a short message. |
| `witty.resize(height)` | For a view inside another page. |
| `witty.close(result)` | Closes the view. A view that gives something closes with its result, below. |
| `witty.image(item, { kind, width })` | The address of an item's picture, below. |
| `witty.images(items, { kind, width })` | The addresses of up to 200 items' pictures in one call, for a grid: `{ images: [{ item, url } or { item, error }] }`, in order. |
| `witty.pickImage({ kind: "logo", query? })` | Opens the host's logo chooser, below. |
| `witty.save({ name, type, data })` | Saves a file the view made, below. |
| `witty.storage.get/set/remove/keys` | What the module keeps for the person, below. |
| `witty.settings.get/save`, `witty.on('settings', fn)` | The person's own settings of the module, below. |
| `witty.socket(operation, { path, query })` | Opens a WebSocket to one of the module's routes, below. |
| `witty.media(operation, { path, query })` | The address of audio or video one of the module's routes streams, below. |
| `witty.media({ stream })` | The address of a stream the module started with `startTranscode` for this person, from the `url` it was answered: a view has no sign-in, so it can't play that `url` itself. It lasts a day, or until the stream ends. |
| `witty.on(name, fn)` | Hears `theme.changed`, `visibility`, `settings`, `params` and `message`; answers `back` and `control`, below. |
| `witty.reader.*` | The calls of a reader view: the book's pages, file and chapters, search, progress and a log line. Annotations, settings and definitions are the reader module's own routes, called with `witty.call`. See "Readers", below. |

## Saving a file the view made

A view's frame is sandboxed without downloads, so `<a download>` does nothing in it. A view that makes a file (an export, a report, an image) hands it to the host: `await witty.save({ name, type, data })` answers `{ saved }`. A file that is too big to hand over, or that the module makes, comes from a route instead: `await witty.save({ name, type, operationId, path?, query? })` names a GET route of the module's own, and the host downloads it straight to disk.

- `name` is a file name with no folder: 1 to 120 characters, none of `/ \ : * ? " < > |` or a control character, and not `.` or `..`.
- `type` is a media type such as `text/csv; charset=utf-8` or `image/png`.
- `data` is text, an `ArrayBuffer` (transferred, so the view no longer has it) or a `Blob`: **at most 64 MB**, and for text, 64 MB of what it is written out as (UTF-8, in the schema as the JSON string). The bridge refuses more before it sends anything, and a host refuses it too. A host that checks messages against the schema describes bytes as `{ "byteLength": n }` (the schema's `binary`), since JSON can't hold them.
- The host puts the file where the person chooses, or downloads it under that name, and answers `{ saved: true }`. A person who says no gets `{ saved: false }`. A refused file is an error naming what is wrong.
- The view can't read the file again, and the host never opens it.
- **From a route** (`operationId`, with its `path` and `query`, and no `data`): the host asks the route for the person looking and writes its answer to disk as it comes, with **no size cap** and in constant memory, so a file of several GB is fine. Where the route answers `Range` (206 with `Content-Range`), a download that stopped goes on where it was. Give `data` or `operationId`, not both.

WittyStudio downloads the file itself and says what it saved under the view; a route's file is downloaded by the browser as it comes. In tests, `WittyHost::save(person, operation, path, query, to)` streams a route to a file, resuming with `Range` when the file has bytes already.

## Bytes in an answer

`witty.call` answers the route's JSON, unless the route's response content type is `image/*`, `audio/*`, `video/*` or `application/octet-stream` (a parameter such as `; codecs=` doesn't matter): then it answers the bytes as an `ArrayBuffer`. A view shows them from a `blob:` address:

```js
const png = await witty.call('logo', { path: { id: 4 } })
img.src = URL.createObjectURL(new Blob([png], { type: 'image/png' }))
```

- The view's `img-src` and `media-src` allow `blob:`, so an `<img>`, `<audio>` or `<video>` plays it. `witty.media` addresses are also allowed in `img-src`, and `witty.image` addresses in both.
- The answer is whole in memory, so use `witty.media` for anything long (a film, a stream), which seeks and streams.
- An error answer (status 400 and up) is always JSON, whatever the type, and arrives as a `WittyError` whose `problem` is the whole problem the host or module gave: `{ status, code, title?, detail?, fix? }`.
- `witty_schemas::is_binary_type` is the check a Rust host uses, and `callResult` in the bridge schema lists the types.

## What a view keeps: `witty.storage`

`witty.storage.get(key)`, `.set(key, value)`, `.remove(key)` and `.keys()` keep small things for the person (a last filter, a collapsed panel), scoped to **the person and the module**: every view of the module shares them, and no other module or person sees them. The server keeps them, so they follow the person to each device. Prefix a key with the view's name when only one view should use it.

- A key is 1 to 128 characters. A value is any JSON (`get` answers `undefined` for a key that isn't kept).
- A value is at most **64 KiB**, and a module keeps at most **1 MiB for each person**: every key and value, written out as JSON. A `set` that would go over is refused with **WM4021** and changes nothing; the bridge also refuses a single value of more than 64 KiB before it sends it.
- In WittyMediaServer it lives at the server's `/api/v2/modules/<id>/storage/`, so a module's own routes can't start with `storage/` (WM1032). It goes when the module is removed. Keep what the module itself needs in the module (a route), not here.
- WittyStudio keeps it in memory, for the person chosen above the view, until Studio stops.

## The person's settings: `witty.settings`

A module's `settings.json` properties marked `"x-witty-scope": "person"` are set by each person for themselves. A view can read and change the person's own:

- `await witty.settings.get()` answers `{ values }`: the person's values for those properties, with the defaults where they set nothing.
- `await witty.settings.save(values)` keeps `values` (only those keys; `null` puts a default back) and answers `{ values }` as the person has them now. A key that is not a person's property (a server setting, or not in `settings.json`), or a value that doesn't fit `settings.json`, is refused with the code a host uses for a schema misfit, **WM3002**, and nothing is kept.
- `witty.on('settings', ({ values }) => ...)` hears the person's values when they change (from the app's settings page, another view, or this one).

## Opening, playing and casting

- `witty.navigate({ view, params? })` opens **another view of the same module**; `witty.navigate({ page, params? })` opens a page of the app, by its SDUI page id. **Exactly one** of `view` and `page` is allowed. `params` is an object of text, numbers and true or false, at most 4 KB written out; the opened view has it as `witty.params`. (An item or library is opened with `page`.) In an app of the module's own (`witty.hello.app`), `witty.navigate({ page: "folders" })` opens the app's settings of its folders.
- `witty.play({ item, at?, mini? })` or `witty.play({ stream, at?, mini? })` hands playback to the app's own player: exactly one of `item` (an item id), `key` (the module's own name of what to play: the host asks the module with `playOpen`, see [EXTENSION-POINTS.md](EXTENSION-POINTS.md#playing-without-a-page-open-and-playopen)) and `stream` (an `http://` or `https://` address of a network stream, which may come with `title`, `subtitle` and `live: true`). `at` is the seconds to begin at, and `mini: true` is the player's corner mode.
- `witty.share({ item })` or `witty.share({ items, title? })` opens the **app's own share dialog** for an item, or for at most 500, such as an album's. It answers `{ result: 'done' }` or `{ result: 'cancelled' }`, and never with whom. An item the person may not see refuses the whole call. `WittyHost::shareable` is that check.
- `witty.cast({ item?, view?, params? })` opens the host's device picker and answers `{ device: { id, name } }`, or `{ cancelled: true }` when the person picks none or the host has no device to offer. It casts the `item`, a `key` of the module's own, or a `view` of this module (one of them), or what is playing when neither is given. WittyStudio offers two made-up devices, and a setting above the view says which one the picker picks (none, so cancelled, at first).
- `witty.copy({ text })` puts `text` on the person's clipboard and answers `{ copied: true }`. The text is at most 1 MiB, or the call is a bad request. Where the app can't, it shows its own "Press Ctrl+C to copy" with the text selected and answers `{ copied: false }`. A view never uses `navigator.clipboard`, so every app behaves the same.
- `witty.open({ url })` opens a link outside the app, in the system browser or mail app, under the host's link rules. Only `http:`, `https:` and `mailto:` addresses of at most 2 KiB; anything else is a bad request. It answers `{ opened: true }`, or `{ opened: false }` when the link rules refuse it.

## The host asks the view: `back` and `control`

`witty.on('back', fn)` and `witty.on('control', fn)` are asked, not told: the host sends a request and waits for the view's answer, which may be a promise. It waits a second, and 15 seconds for `control` with `stop`.

- **`back`**: the person went back (a back button, a remote's back key, a swipe). A listener that returns `true` (or a promise of `true`) says the view handled it (it closed a panel, say), and the host does nothing more. Anything else, or no listener, and the host goes back itself.
- **`control`**: `fn({ action, value? })` with `action` one of `play`, `pause`, `seek`, `skip`, `stop`, `next`, `previous`, `volume`, from a remote, a media key, a headset, the lock screen: only what the view said it takes, with [`witty.controls`](#what-a-view-takes-control-of-wittycontrols). `value` is seconds for `seek` (to that time, 0 or more), seconds for `skip` (from where it is, negative to go back, as Rewind and Fast-forward send), and 0 to 1 for `volume`, and is left out for the rest. Before the app closes any view it asks `stop`, too.

| The answer to `control` | What the app does |
| --- | --- |
| `true` | The view did it. Nothing more |
| `false`, anything else, or no listener | It isn't the view's: the app may act itself. After `stop` it closes the view |
| `'refused'` | It is the view's, and can't be done now. The app keeps the view open and says so |
| No answer in time | As `false`. After `stop` the view stays open, the app says that it isn't answering, and offers **Close anyway** |

The app asks `stop` however the view is left: Back, a link to another place, a play queue that goes on, or its layer's Close. While it waits it shows that it is busy. The person can always close the view by hand, after a warning. A view with no `control` listener is closed at once.

```js
witty.on('control', ({ action, value }) => {
  if (action === 'pause') { video.pause(); return true }
  if (action === 'seek') { video.currentTime = value; return true }
  if (action === 'skip') { video.currentTime += value; return true }
  if (action === 'stop') return save().then(() => true, () => 'refused')
})
```

### What a view takes control of: `witty.controls`

```js
witty.controls(playing ? ['pause', 'seek', 'skip', 'next'] : ['play', 'seek'])
```

`witty.controls(actions)` tells the app which `control` actions the view takes now, each at most once. It works for every open view, with or without an `extends.players` entry.

- Each call **replaces** the last list, so call it when something changes: `pause` while it plays, `play` while it is paused. For the one key that does both, an app sends whichever is listed; with both, `pause` first and then the other of the last one.
- An empty list, or no call since the view loaded, takes nothing. Only a view of an `extends.players` entry takes every action until it sends a list.
- The app sends only what is listed. `stop` is the exception: it is always asked before a view is closed. List it when a stop button should stop what plays, too.
- With more than one view open, the one furthest in front that takes the action is asked. While the app's own player is open, the keys are the player's.
- The system's now-playing buttons follow the list. A browser gives them to the frame that plays, so the bridge hears them in the view and calls the same `control` listener. Set `navigator.mediaSession.metadata` in the view for the title and the picture.

WittyStudio shows the list under the view, and lets only what is in it be asked.

**Keys the view doesn't use** go back to the app. A keydown of Escape, the Back keys (`GoBack`, `BrowserBack`) or a media key (`MediaPlayPause`, `MediaTrackNext`, `MediaRewind` and the rest) whose default the view didn't prevent is sent to the host (`key`), after every handler of the page has had it: Escape and Back are then the app's own Back, without asking the view `back` again, and the media keys go to the app's player, or without one to the view that takes them. A view that uses a key calls `event.preventDefault()` on it. On a television (`hello.device` is `"tv"`) the arrow keys come back too, so that a person never gets stuck in a view: an arrow the view didn't use, pressed where no field uses it and nothing scrolls further that way, moves the focus out of the view on that side. So a view that moves its focus with the arrows prevents the default of each one it uses, and lets the others go.

**Addresses in a view are relative.** The app opens a view at a signed address of its files that is good for up to an hour, so `src="witty.js"` and `href="style.css"` work and an absolute `/api/v2/modules/...` path doesn't. `witty check` says WM7001 for a path that starts with `/`.

## The host kit

A view may start a worker (`new Worker(...)`, as pdf.js does) from its own files or from `blob:`, and its `script-src` has `'wasm-unsafe-eval'`, so it can run its own WebAssembly. Every view's `script-src` allows its own files and `http://<host>/api/kit/`, where the host serves **vetted shared scripts**: a view loads one with `<script src="/api/kit/hls.js">` (`import` of a module works too), and it is the same file on every host of the same SDK version, cached for good (`immutable`). `/api/kit/hls.js` is **hls.js, provided by hosts**: use it to play HLS streams (the `witty.media` and `witty.image` addresses) in a browser without native HLS. A view can't load any other script from outside itself. WittyStudio serves `/api/kit/<file>` from `kit/view/` of the SDK, where hls.js is to be vendored with its licence, pinned per SDK version (see `kit/view/README.md`); until it is, the address is a 404 and a view should check `Hls.isSupported()` after loading and fall back to the video element's own HLS where it has it.

## The look: theme tokens

`hello.theme` is `{ mode: "light" | "dark", tokens }`, and `theme.changed` tells the same when the person changes it. `tokens` has **exactly** these, all always there: `surface`, `surfaceRaised`, `text`, `textMuted`, `accent`, `onAccent`, `border`, `field`, `danger`, `focus` (CSS colour strings), `radius` (a number, pixels) and `font` (a `font-family` value). `connect()` sets each as a CSS variable on `:root` in kebab-case, on hello and on every `theme.changed`: `--surface`, `--surface-raised`, `--text`, `--text-muted`, `--accent`, `--on-accent`, `--border`, `--field`, `--danger`, `--focus`, `--radius` (as `8px`) and `--font`. A view styles itself with `var(--surface)` and follows the app's look with no more code.

**Buttons.** A look can give its buttons another corner than its cards, such as round ones: `theme.controlRadius`, in pixels. `connect()` sets it as `--control-radius`, and as the same as `--radius` when the look has no other, so buttons and chips take `border-radius: var(--control-radius)`.

**Headings.** A look can write its headings in another font than its text: `theme.headingFont`, a `font-family` value. `connect()` sets it as `--heading-font`, and as the same as `--font` when the look has no other, so headings take `font-family: var(--heading-font)`.

**A world's values.** A view on a page of a module's [world](screens/README.md#a-world-of-its-own) gets that world's theme: its colours, corners and fonts as ever, and the `values` the module gave it, such as how many rows a board has. They are in `theme.values`, and `connect()` sets each plain one as `--v-<name>`. They change with the theme the person chooses, so listen for `theme`.

**Light and dark.** `connect()` sets `data-mode` on `:root` to `light` or `dark`, and `color-scheme` there too, so that a browser's own fields, lists and scroll bars go with the look. Don't set another one on `:root`: where it differs from the app's page, the browser gives the view an opaque background. An app that shows views in a page sets `color-scheme` on its own `:root` to the look's mode.

**One heading.** A page whose view has `ownHeading` gets no title from the app, and the app puts its own buttons for the page (Customize, Manage) at the end of the view's first row, over the view. `theme.headingEnd` says how many pixels they take, and `connect()` sets it as `--heading-end`: give the first row `padding-inline-end: var(--heading-end, 0px)`.

## WebSockets to the module

A view can't open connections itself, so a live page (a chat, a player's progress, a game's input) asks the bridge for one. The module says which routes may be sockets, in its routes document:

```json
"/rooms/{id}/live": { "get": { "operationId": "live", "x-witty-auth": "user", "x-witty-socket": true, "parameters": [ ... ], "responses": { "101": {} } } }
```

- `x-witty-socket: true` is only for a `GET` route with `x-witty-auth` `user` or `ticket` (not `host`, which is for the host's own reads). `witty check` says WM1017 for anything else.
- In the module, `Module::new().socket("live", |cx, mut socket| async move { ... })` answers it. `socket.recv().await` gives `Message::Text` or `Message::Binary` and `None` when the view has gone; `socket.send(...)` and `socket.sender()` (which can go to other tasks) send. `socket.path("id")` and `socket.query("name")` give what the view asked for. The socket closes when the handler returns, with an error when the handler fails.
- In the view, `const ws = await witty.socket('live', { path: { id: 4 }, query: { since: 'x' } })` returns a browser `WebSocket`, already connecting. Set `ws.binaryType = 'arraybuffer'` for bytes.

How it works, and what is held to:

- The bridge answers `{ url }`, a `ws://` or `wss://` address of the module's own route under `/api/v2/modules/<id>/`, signed for that person, view and route. It works for **60 seconds and one connection**, and the open connection lasts on: an address seen later in a log can't be used again. The view's `connect-src` allows exactly that address's prefix and nothing else.
- The host passes the frames both ways to the module's process: an HTTP/1.1 upgrade over the module's local socket (a Unix socket, a named pipe on Windows), made by `witty-hostkit`, which WittyHost and the media server share.
- A message is at most **1 MB** (the host closes the socket with code 1009 and WM5008). A module has at most **64 sockets open** (WM5007). The host pings, and closes a socket with nothing heard for **30 seconds** (code 1001, WM5009). A connection with a wrong, changed, expired or another person's address is refused (WM2009).
- A module whose process stops or crashes closes its sockets (code 1011). A socket that is open counts as busy: the process isn't stopped for being idle.
- `witty dev` and WittyStudio do the same, for the made-up person chosen above the view.

## Audio and video from the module

A view may play what the module streams (a film it reads from a folder, a stream it makes). `await witty.media('clip', { path: { id: 4 }, query: { t: 30 } })` answers a string, an address for `<audio>` or `<video>`:

```js
video.src = await witty.media('clip', { path: { id: 4 } })
```

- The operation is a **GET** route of the module's own, not a socket, that streams the bytes and **answers a `Range`** as a file does (`206`, `Content-Range`, `Accept-Ranges: bytes`), so the player can seek. `x-witty-auth` is `user` or `ticket`; a route for administrators is refused to anyone else.
- The address is the module's own route under `/api/v2/modules/<id>/`, signed for that person, view and route, and **works for up to an hour**: ask again when it has run out (a media element that fails to load is the time). The host passes the request, with its `Range`, `If-Range` and `If-None-Match`, to the module's process and the answer back **as it comes**, so nothing is held whole. The process isn't stopped while a stream is open.
- The view's `media-src` (and `img-src`, so the address works for an image too) allow exactly that address's prefix, and `blob:`. Nothing else outside the view.
- A mismatched, changed, expired or another person's address is refused (WM2009). `witty dev` does the same for the made-up person chosen above the view.

A player whose playback should go on when the view closes names the route in `extends.players`: see [EXTENSION-POINTS.md](EXTENSION-POINTS.md).

## Bytes in a request

A route whose request body is bytes says so, with a limit:

```json
"/clips/{id}": { "put": { "operationId": "putClip", "x-witty-auth": "user", "x-witty-max-body": 52428800,
  "requestBody": { "content": { "application/octet-stream": { "schema": { "type": "string", "format": "binary" } } } }, "responses": { "204": {} } } }
```

- `x-witty-max-body` is a number of bytes from 1 to 4294967296 (4 GB); `witty check` says WM1021 for any other. A raw body needs it, or `"x-witty-body": "stream"` in its place for one with **no cap** (an upload of a whole disc, say): not both. A route with a JSON body that says none takes 1 MB. A body is JSON or `application/octet-stream`; nothing else is a body, and only bytes can be a stream.
- The host holds the request to it: one that says (`Content-Length`) it is longer is refused at once (413, WM5011); one that goes on past it is cut off while it streams, so the module's read fails.
- The host **streams** it to the module, never whole, and in constant memory however long it is. In the module the handler takes `witty::web::BodyStream` and reads `body.next().await` piece by piece (or `witty::web::Body`, as with `axum`).
- In the view, `witty.call('putClip', { path: { id: 4 }, body: arrayBuffer })` takes an `ArrayBuffer` (transferred, so the view no longer has it) or a `Blob` as `body`.

## Pictures of the server

A view's content rules allow its own files and nothing from outside, so the server's pictures need the bridge. `await witty.image(item, { kind, width })` answers `{ url }`:

- `kind` is `"poster"` (the poster or cover, the default), `"backdrop"`, `"logo"` or `"thumbnail"` (the title's logo, which a module may set with `putItemPicture`). `width` is at most 4096.
- `kind: "motion"` is the item's motion clip, the video of a live photo, for a `<video>`'s `src` (`width` is ignored): `video.src = (await witty.image(item.id, { kind: 'motion' })).url`. An item with no clip is answered with an error, code `WM4008`, not an address, so catch it and leave the Live button out. The view's `media-src` has the server's address for it and nothing else outside the view.
- The address serves that item's picture to this view, for the person looking, and only if they may see the item. In WittyMediaServer it is the server's signed image address. It works for up to an hour, so ask again when it has run out (an `<img>` that fails to load is the time).
- The server's address is in the view's `img-src`, so `img.src = url` works with no more in the manifest.

```js
img.src = (await witty.image(item.id, { kind: 'thumbnail', width: 200 })).url
```

`witty dev` answers with made-up pictures of its test library, and its view frame has the same rules.

## Choosing a picture

`await witty.pickImage({ kind: "logo", query })` opens the host's own chooser, where the person searches, uploads or chooses none. It answers `{ ref }` for a logo of the host, `{ none: true }` when they chose none, and `null` when they cancelled, so check for `null` first. `kind` is only `"logo"` for now. `query` is at most 100 characters and is what the search starts with. WittyStudio answers from a small made-up list, and its Views page has a select for what the chooser picks.

## What the view runs on

`hello.device` is always there, and is one of `"tv"`, `"phone"`, `"tablet"`, `"desktop"` or `"web"`. `"tv"` means the app runs as the 10-foot UI, which a remote's keys drive: draw big targets, move focus with the arrow keys and don't rely on a pointer. WittyStudio's Views page has a Device select (desktop to begin with).

## Pictures from outside hosts

A map needs its tile servers. List their origins in the manifest:

```json
"views": { "map": { "root": "web", "images": ["https://tiles.example.org"] } }
```

- Origins only: `https://host` or `https://host:port`, in lower case, no path, query, user name or wildcard. At most 8. Anything else is refused by `witty check` with WM1015.
- They are added to that view's `img-src` and to nothing else: scripts, styles, fonts, frames and `fetch` still can't leave.
- When the **owner chooses the host**, such as a map's tile server, name the setting instead: `"imageSettings": ["tiles"]`, at most 4. It is a server setting of `"format": "uri"` or `"format": "address-template"` (WM1091), and the view may load pictures from the origin of the address an administrator saves there. Only https and only a name on the internet: an address in numbers, in the home network or on the server is refused when it is saved (WM4057). Only an administrator changes it, never the module itself. The view reads the address with `witty.settings`, or from its module.
- **`"format": "address-template"`** is the whole address of a map's tiles in one setting: `https://{s:a,b,c}.tiles.example.org/{z}/{x}/{y}.png?key=…`. `{z}`, `{x}` and `{y}` are each there once, after the host. The first part of the host may be a list, `{s:a,b,c}`, of 1 to 8 names, and the view may load from each. The same rules hold as for any `imageSettings` address, on every name: https, and a host on the internet. A default that breaks them is WM1093, and a saved value WM4057. `tileAddress(template, { z, x, y })` of `bridge.js` makes a tile's address.
- They let the person's browser reach outside, so they are shown to an administrator with the module's permissions when it is installed, as `network` hosts are. A catalogue lists them in `viewImages` of each version, so a store can show them before anything is downloaded. `viewImageSettings` lists what the `imageSettings` are called.

## What a view is given: `params`

The page that places a view can give it a few facts, such as `{ "library": "12" }` from a screens NativeView. They arrive as `params` in the answer to `hello`, and `witty.params` is that object after `connect()` (an empty one when nothing was given). It is an object of at most 16 KB written out; a host never sends more. `witty dev` and WittyStudio's Views page have a text box of JSON for it, per view.

```js
const witty = await connect()
const library = witty.params.library
```

A view opened by an `extends.actions` entry with `run: { "view": "<name>" }` is given `params: { "item": "<id>" }` for an action `on: "item"`, and `{ "library": "<id>" }` for `on: "library"` (see [EXTENSION-POINTS.md](EXTENSION-POINTS.md), Item actions). A view opened by `witty.navigate` has the `params` it was given.

**Opened again while it is open.** When the app opens the view that is on the screen already (a `navigate` from the view itself, a link, an action, a notification), the page **isn't loaded again**. The host sends the bridge's `params` notification, `witty.params` is the new object, and `witty.on('params', (params) => ...)` hears it. The view shows what they say. The app keeps a step in its history for each, so Back sends the earlier `params` the same way (after `back` was asked and not handled). It comes for the same params too: the person asked for them again.

```js
const show = ({ album }) => album ? openAlbum(album) : openAll()
show(witty.params)
witty.on('params', show)
```

## What a view gives: dialogs and `close(result)`

A view that is opened to choose something is a dialog: the app opens it over what the person was doing, and takes the answer when it closes. The manifest says so, and says what it gives:

```json
"views": { "pick": { "root": "web", "display": "dialog", "gives": "folders", "fallback": false } }
```

- `display` is `"page"` (the default) or `"dialog"`.
- `gives` is a closed set, for now only `"folders"`. It is only allowed on a view with `display: "dialog"`; `witty check` says WM1016 otherwise, and WM1003 for a value that isn't in the set.
- The view closes with `witty.close(result)`, where `result` is any JSON of at most 64 KB written out (the bridge refuses more). The host hands it to whoever opened the view. `witty.close()` with nothing means the person closed it without choosing.
- For `"folders"` the result is `{ "folders": ["/whole/path", ...] }`: whole paths on the server, from the module's own routes (which call the Host API's `listPlaces` and `listFolder`, so the module needs `files.browse`). A host checks the shape before it uses the result.

Which module answers WittyMediaServer's **Browse folders** button is the one whose view has `gives: "folders"`. A server with none keeps the box where a path is typed; how it chooses among several is the server's to decide.

WittyStudio shows what a dialog closed with, under the view, and says when a host would refuse it (too big, or not the shape its `gives` needs).

## A held library's page

A library a module holds (`createLibrary`, capability `library.write`) has its kind's page made by
the module, not by the server: the module takes the kind page over with a screens takeover, and the
page's view uses the bridge's `image` for the pictures it set with `putItemPicture`.

## Readers

A reader is a view that opens a book. The manifest says which formats it reads, and the app opens it when a person opens a book of one of them:

```json
"views": { "read": { "root": "web", "fallback": false } },
"extends": { "readers": [{ "formats": ["cbz", "pdf", "epub"], "view": "read" }] }
```

`witty check` says WM1006 when `extends.readers[].view` isn't one of the module's `views`. A view of a reader doesn't draw on a TV that has no web views, so it usually has `fallback: false`.


### Who answers what: `book: true`

A reader that takes books apart itself says `book: true`. Taking a book apart (its formats, chapters, comic archives, DjVu) is then the module's work, and the host only asks for the result:

```json
"extends": { "readers": [{ "formats": ["cbz", "epub"], "view": "read", "book": true }] }
```

For an item whose format the entry lists, the module answers the book half of the calls below, and the host keeps the rest:

| Call | Answered by | How |
| --- | --- | --- |
| `reader.info`, `reader.search`, `reader.words` | the module | The host asks `readerInfo`, `readerSearch` and `readerWords` and gives the view the JSON as it is. |
| `reader.page`, `reader.chapter` | the module | The view is given a signed address as ever; when it opens it, the host asks `readerPage` or `readerChapter` and passes the body on with its `Content-Type`. |
| `reader.file`, `reader.progress`, `reader.report` | the host | A module has no part in them. |

With no `book: true` entry for the item's format, the host answers all of them itself.

The module has four routes, and a fifth if it knows the words of a page, all `x-witty-auth: "host"` (only the host asks them; a person or a ticket gets 404), all `GET`, with the item the view was opened for in the path. `witty check` says WM1033 when one is missing or its operationId, method, path, query parameter or `x-witty-auth` is not as below.

| operationId | Route | Query | Answers |
| --- | --- | --- | --- |
| `readerInfo` | `/reader/{item}/info` | | JSON as `reader.info` (schema `readerInfoResult`): `{ pages }` for a comic, `{ pages, toc, sizes }` for a PDF, `{ spine, toc, words }` for an EPUB, each with `title` and `author` when the book says them. At most 8 MiB. |
| `readerPage` | `/reader/{item}/pages/{n}` | | The bytes of page `n` (from 0) as an image, with its `Content-Type`. At most 16 MiB. |
| `readerChapter` | `/reader/{item}/chapter` | `path`: a path from `spine` | The chapter as sanitised HTML, with its pictures inline as `data:` addresses so the view needs no more calls, `Content-Type: text/html`. No script, frame, event handler or address that runs code. At most 8 MiB. |
| `readerSearch` | `/reader/{item}/search` | `q` | JSON as `reader.search` (schema `readerSearchResult`): `{ hits }`, at most 200 of `{ chapter, snippet, quote, prefix }`; the host cuts a longer list. At most 8 MiB. |
| `readerWords` (may be left out) | `/reader/{item}/pages/{n}/words` | | JSON as `reader.words` (schema `readerWordsResult`): `{ words }`, each `{ text, box, after? }` in the order they are read, at most 20,000. A page that is only a picture has none. At most 8 MiB. Without the route the call is answered with 501. |

An answer over its limit, one that isn't what it should be, or a status that isn't 2xx is an error for the view (502 with WM3004; a 404 stays 404). The module reads the book's bytes with the Host API's `readItemFile`, which takes `Range` (at most 4 MiB a call), so it never has to hold a whole file.

### What the host opens a reader with

When a view is opened for an item, the answer to `hello` carries these `params` (also `witty.params`, [schema `readerParams`](../schemas/7/view-bridge.json)):

| | |
| --- | --- |
| `item` | The item. The view's `reader.*` calls are about this item and no other. |
| `format` | `epub`, `pdf`, `cbz`, or any other format the reader's entry lists in `formats`, in lower case. |
| `reading` | Comics only: `ltr`, `rtl` or `webtoon`. |
| `start` | Where this person stopped: the chapter or page, plus how far into it as a fraction (`2.35` is a third of the way into the page at index 2). 0 for a book not begun. |
| `key` | A stable id of the book, for settings that belong to one book. |
| `book` | `{ title, author?, year? }` (WittyInk's `BookMeta`), and whatever else the host knows: ignore what you don't know. |

Nothing in `params` is an address or a secret: pictures, the file and chapters are asked for with the calls below.

### The calls

They are only for a reader view, and only about its own item. In any other view, or when the host opened it for no book, they are answered with `WM4015`; an item that isn't a book, or whose format the view's entry doesn't list, with `WM4019`. A book can't do everything: a page of an EPUB or a chapter of a comic is `WM4016`.

| Call | Answers |
| --- | --- |
| `witty.reader.info()` | A comic: `{ pages }`. An EPUB: `{ spine, toc, words }` (the paths `chapter` takes, the table of contents, and the words of each chapter). A PDF: `{ pages }`. |
| `witty.reader.page(n)` | `{ url }`: page `n` (from 0) of a comic, as a picture. A short-lived signed address, good for 10 minutes, for this person, this item and this page, in the view's `img-src`. |
| `witty.reader.file()` | `{ url, size }`: the book's bytes, for pdf.js. A signed address good for an hour that answers range requests (`206` with `Content-Range`, `Accept-Ranges: bytes`, and CORS that lets the view read them). |
| `witty.reader.chapter(path)` | `{ url }`: an EPUB chapter's HTML, which the host has made safe, good for 10 minutes. See "Loading a chapter". |
| `witty.reader.search(q)` | `{ hits }`: at most 200 of `{ chapter, snippet, quote, prefix }`. |
| `witty.reader.progress(position, total)` | `{}`: where the person is. The host keeps every call, so the view debounces. |
| `witty.reader.report(level, message, detail)` | `{}`: a line for the host's log. `level` is `error`, `warn` or `info`; `message` is at most 200 characters and fixed text, such as "a chapter could not be loaded": **never book text, never an address** (it has a ticket in it). `detail` is `{ stack?, page? }`. |

Annotations, bookmarks, the reader settings and dictionary lookups are not bridge calls: they are the reader module's own data, and the view calls the module's person routes with `witty.call` (the module declares them in its routes document, `x-witty-auth: "user"`):

| Operation | Route | What |
| --- | --- | --- |
| list, add | `GET`, `POST /reader/{item}/annotations` | This person's annotations in the book (a bookmark, highlight or ink stroke), and a new one. |
| update, remove | `PUT`, `DELETE /reader/{item}/annotations/{id}` | One of them. An id that isn't this person's, in this book, is a 404. |
| get, save | `GET`, `PUT /reader/settings` | The reader settings of this person. |
| define | `GET /reader/define?word=` | The definitions of a word. |

The module keeps the limits: at most 10,000 annotations per person and book, an annotation's `data` (ink) at most 256 KB written out, and the reader settings at most 16 KB written out. A call that would go over is refused, and changes nothing.

### The view's content rules

A reader view has the rules of every view, and two more sources, both for `http://<host>/api/reader/` only (the folder of readers' addresses, which only a ticket made for one item and one page, chapter or file opens):

- `img-src` has it, so `img.src = (await witty.reader.page(n)).url` works.
- `connect-src` has it, so `fetch(url)` and pdf.js can read the file and the chapters. A view that is no reader has no `connect-src` and can't `fetch` anything.

A prefix is the finest a content rule can name: it is written before the view loads, and the view doesn't know its book yet. The ticket is what makes each address one page, chapter or file.

### Loading a chapter

WittyEbook (the 0.9 reader) put the chapter in an `<iframe sandbox="allow-same-origin" src=...>` and reached into its `contentDocument` for selections, highlights, links, footnotes and page measuring. That can't work in a view, twice over:

- a frame of the server's address isn't allowed by the view's rules, and
- a view has an opaque origin and its sandbox passes down to every frame inside it, so a nested frame, even one made from `srcdoc`, is a different origin again, and `contentDocument` is `null`. (WittyStudio's page test checks this.)

So **`fetch` the chapter's HTML and put it in the view's own document**, in a shadow root so the chapter's styles stay its own:

```js
const html = await (await fetch((await witty.reader.chapter(path)).url)).text()
const root = box.attachShadow({ mode: 'open' })
root.innerHTML = html // no script runs: the host removed it, and the view's rules would stop it
// root is the document the reader selects in, marks up (<mark>), measures and links from
```

The change in WittyEbook is small: where it had `frame.contentDocument` it has `root` (a `ShadowRoot`, with `querySelector`, `getElementById`, `getSelection` where the browser has it) and it measures the box instead of the frame's window; its own keys, pointer and scroll handlers go on the box. The host makes the HTML safe (no script, frame, object or event handler, no `javascript:` address) and puts what the chapter needs inline: its styles and its pictures as `data:` addresses, which `img-src` allows. A footnote in another chapter is read the same way, with `fetch`. The kit's `chapterHtml(path)` does the fetch.

### The reader kit

`sdk/ts/reader.js` (copy it next to `witty.js`) makes one object of the book the view was opened for:

```js
import { connect } from './witty.js'
import { readerHost } from './witty-reader.js'
const host = await readerHost(await connect())
```

- `key`, `book`, `format`, `reading` and `start` are the view's params.
- One of these is there, by what `reader.info` says the book is made of and not by its format's name (so a CBR is a `comic` and an FB2 is an `epub`):
  - `comic`: `{ pages, pageUrl(n) }`.
  - `epub`: `{ info: { spine, toc, words, language }, chapterUrl(path), chapterHtml(path), search(q) }`. `chapterHtml` is the chapter's HTML, to put in a shadow root (see "Loading a chapter"); it asks again once if the address ran out.
  - `pdf`: `{ url }`, for pdf.js. `wasmUrl` and `iccUrl` are the reader's own files.
- `pageUrl` and `chapterUrl` answer a promise. Addresses run out and are made per page, so the kit keeps each one for 8 minutes and asks only once at a time.
- `failure` (`{ message, code, status, fix }`) is there in their place when the book can't be read: show it.
- `saveProgress(position, total)` saves a moment after the last turn, and at once when the page is hidden or the book closes. `flushProgress()` saves now.
- `toast`, `close` and `report` are the bridge's, with no promise to wait for.

A person's notes, the reader settings and definitions are the module's routes (above). WittyInk's `adaptHost(witty, host)` adds them to this object as `annotations`, `settings` and `define`.

`witty dev` and WittyStudio run a made-up library of one book of each format (a comic of five pictures drawn by code, a PDF of a few hundred bytes, an EPUB of two chapters), and the Views page has a list, "Open as a reader for", for a view that `extends.readers` names. Progress and reports are kept for the people of the test host; annotations and settings are the module's own. The test host's chapter sanitiser is a few lines for its own made-up chapters; a real host's is stricter.

## What not every host can do

`witty.can('cast')`, `witty.can('share')` and `witty.can('people')` say whether the host can send something to
another device, has a share dialog, and has more than one person. Leave the control out when it is false: a host
that doesn't say it can't. A module hears the same in `can` of the Host API's `hello`.
