# Custom views

A view is a static web app in `views.<name>.root`, run by the app in a sandboxed frame with an opaque origin and no token. It can't reach the network, the app around it or the module's routes itself: it asks over the view bridge (`sdk/ts/bridge.js`, copied into a new view as `web/witty.js`; the messages are `schemas/7/view-bridge.json`), and the host makes the call as the person looking.

```js
import { connect } from './witty.js'
const witty = await connect()
```

| Method | What it does |
| --- | --- |
| `witty.hello` | Who is looking, the theme, the language and what opened the view. |
| `witty.params` | What the page that placed the view gave it, from `hello`: an object of at most 16 KB, `{}` when nothing was given. |
| `witty.call(operation, { path, query, body })` | Calls one of the module's own routes, as the person. |
| `witty.navigate(to)`, `witty.play(item, position)` | Opens something in the app, or plays an item. |
| `witty.notify(text, tone)` | Shows a short message. |
| `witty.resize(height)` | For a view inside another page. |
| `witty.close(result)` | Closes the view. A view that gives something closes with its result, below. |
| `witty.image(item, { kind, width })` | The address of an item's picture, below. |
| `witty.save(name, type, text)` | Saves a file the view made, below. |
| `witty.socket(operation, { path, query })` | Opens a WebSocket to one of the module's routes, below. |
| `witty.media(operation, { path, query })` | The address of audio or video one of the module's routes streams, below. |

## Saving a file the view made

A view's frame is sandboxed without downloads, so `<a download>` does nothing in it. A view that makes a file (an export, a report) hands it to the host: `await witty.save(name, type, text)` answers `{ saved }`.

- `name` is a file name with no folder: 1 to 120 characters, none of `/ \ : * ? " < > |` or a control character, and not `.` or `..`.
- `type` is a media type such as `text/csv; charset=utf-8` or `application/json`.
- `text` is at most 8 MB. The bridge refuses more before it sends anything, and a host refuses it too.
- The host puts the file where the person chooses, or downloads it under that name, and answers `{ saved: true }`. A person who says no gets `{ saved: false }`. A refused file is an error naming what is wrong.
- The view can't read the file again, and the host never opens it.

WittyStudio downloads the file itself and says what it saved under the view.

## WebSockets to the module

A view can't open connections itself, so a live page (a chat, a player's progress, a game's input) asks the bridge for one. The module says which routes may be sockets, in its routes document:

```json
"/rooms/{id}/live": { "get": { "operationId": "live", "x-witty-auth": "user", "x-witty-socket": true, "parameters": [ ... ], "responses": { "101": {} } } }
```

- `x-witty-socket: true` is only for a `GET` route with `x-witty-auth` `user` or `ticket`. `witty check` says WM1017 for anything else.
- In the module, `Module::new().socket("live", |cx, mut socket| async move { ... })` answers it. `socket.recv().await` gives `Message::Text` or `Message::Binary` and `None` when the view has gone; `socket.send(...)` and `socket.sender()` (which can go to other tasks) send. `socket.path("id")` and `socket.query("name")` give what the view asked for. The socket closes when the handler returns, with an error when the handler fails.
- In the view, `const ws = await witty.socket('live', { path: { id: 4 }, query: { since: 'x' } })` returns a browser `WebSocket`, already connecting. Set `ws.binaryType = 'arraybuffer'` for bytes.

How it works, and what is held to:

- The bridge answers `{ url }`, a `ws://` or `wss://` address on the host, signed for that person, view and route. It works for **60 seconds to connect**, and the open connection lasts on. The view's `connect-src` allows exactly that address's prefix and nothing else.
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
- The address is signed for that person, view and route and **works for about 10 minutes**: ask again when it has run out (a media element that fails to load is the time). The host passes the request, with its `Range`, `If-Range` and `If-None-Match`, to the module's process and the answer back **as it comes**, so nothing is held whole. The process isn't stopped while a stream is open.
- The view's `media-src` (and `img-src`, so the address works for an image too) allow exactly that address's prefix, and `blob:`. Nothing else outside the view.
- A mismatched, changed, expired or another person's address is refused (WM2009). `witty dev` does the same for the made-up person chosen above the view.

A player whose playback should go on when the view closes names the route in `extends.players`: see [EXTENSION-POINTS.md](EXTENSION-POINTS.md).

## Bytes in a request

A route whose request body is bytes says so, with a limit:

```json
"/clips/{id}": { "put": { "operationId": "putClip", "x-witty-auth": "user", "x-witty-max-body": 52428800,
  "requestBody": { "content": { "application/octet-stream": { "schema": { "type": "string", "format": "binary" } } } }, "responses": { "204": {} } } }
```

- `x-witty-max-body` is a number of bytes from 1 to 4294967296 (4 GB); `witty check` says WM1021 for any other. A raw body needs it. A route with a JSON body that says none takes 1 MB. A body is JSON or `application/octet-stream`; nothing else is a body.
- The host holds the request to it: one that says (`Content-Length`) it is longer is refused at once (413, WM5011); one that goes on past it is cut off while it streams, so the module's read fails.
- The host **streams** it to the module, never whole. In the module the handler takes `witty::web::Body` and reads `body.into_data_stream()` piece by piece, as with `axum`.
- In the view, `witty.call('putClip', { path: { id: 4 }, body: arrayBuffer })` takes an `ArrayBuffer` (transferred, so the view no longer has it) or a `Blob` as `body`.

## Pictures of the server

A view's content rules allow its own files and nothing from outside, so the server's pictures need the bridge. `await witty.image(item, { kind, width })` answers `{ url }`:

- `kind` is `"primary"` (the poster or cover, the default), `"backdrop"` or `"thumb"`. `width` is at most 4096.
- `kind: "motion"` is the item's motion clip, the video of a live photo, for a `<video>`'s `src` (`width` is ignored): `video.src = (await witty.image(item.id, { kind: 'motion' })).url`. An item with no clip is answered with an error, code `WM4008`, not an address, so catch it and leave the Live button out. The view's `media-src` has the server's address for it and nothing else outside the view.
- The address serves that item's picture to this view, for the person looking, and only if they may see the item. In WittyMediaServer it is the server's own `/api/items/{id}/image` with a signed ticket. It works for at most 10 minutes, so ask again when it has run out (an `<img>` that fails to load is the time).
- The server's address is in the view's `img-src`, so `img.src = url` works with no more in the manifest.

```js
img.src = (await witty.image(item.id, { kind: 'thumb', width: 200 })).url
```

`witty dev` answers with made-up pictures of its test library, and its view frame has the same rules.

## Pictures from outside hosts

A map needs its tile servers. List their origins in the manifest:

```json
"views": { "map": { "root": "web", "images": ["https://tiles.example.org"] } }
```

- Origins only: `https://host` or `https://host:port`, in lower case, no path, query, user name or wildcard. At most 8. Anything else is refused by `witty check` with WM1015.
- They are added to that view's `img-src` and to nothing else: scripts, styles, fonts, frames and `fetch` still can't leave.
- They let the person's browser reach outside, so they are shown to an administrator with the module's permissions when it is installed, as `network` hosts are. A catalogue lists them in `viewImages` of each version, so a store can show them before anything is downloaded.

## What a view is given: `params`

The page that places a view can give it a few facts, such as `{ "library": "12" }` from a screens NativeView. They arrive as `params` in the answer to `hello`, and `witty.params` is that object after `connect()` (an empty one when nothing was given). It is an object of at most 16 KB written out; a host never sends more. `witty dev` and WittyStudio's Views page have a text box of JSON for it, per view.

```js
const witty = await connect()
const library = witty.params.library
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
page's view uses the bridge's `image` for the pictures it set with `putItemImage`.
