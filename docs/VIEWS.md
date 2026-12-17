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
| `witty.reader.*` | The calls of a reader view: the book's pages, file and chapters, search, annotations, progress, definitions, settings and a log line. See "Readers", below. |

## Saving a file the view made

A view's frame is sandboxed without downloads, so `<a download>` does nothing in it. A view that makes a file (an export, a report) hands it to the host: `await witty.save(name, type, text)` answers `{ saved }`.

- `name` is a file name with no folder: 1 to 120 characters, none of `/ \ : * ? " < > |` or a control character, and not `.` or `..`.
- `type` is a media type such as `text/csv; charset=utf-8` or `application/json`.
- `text` is at most 8 MB. The bridge refuses more before it sends anything, and a host refuses it too.
- The host puts the file where the person chooses, or downloads it under that name, and answers `{ saved: true }`. A person who says no gets `{ saved: false }`. A refused file is an error naming what is wrong.
- The view can't read the file again, and the host never opens it.

WittyStudio downloads the file itself and says what it saved under the view.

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

## Readers

A reader is a view that opens a book. The manifest says which formats it reads, and the app opens it when a person opens a book of one of them:

```json
"views": { "read": { "root": "web", "fallback": false } },
"extends": { "readers": [{ "formats": ["cbz", "pdf", "epub"], "view": "read" }] }
```

`witty check` says WM1006 when `extends.readers[].view` isn't one of the module's `views`. A view of a reader doesn't draw on a TV that has no web views, so it usually has `fallback: false`.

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
| `witty.reader.annotations.list()` | `{ annotations }`: this person's in this book. |
| `witty.reader.annotations.add(annotation)` | `{ annotation }`: a bookmark, highlight or ink stroke (WittyInk's `Ann`); the host makes its `id` and `created`. |
| `witty.reader.annotations.update(id, patch)`, `.remove(id)` | `{}`. An id that isn't this person's, in this book, is a 404. |
| `witty.reader.progress(position, total)` | `{}`: where the person is. The host keeps every call, so the view debounces. |
| `witty.reader.define(word)` | `{ definitions }`, in the free dictionary format (`Definition`). A host with no dictionary answers `WM4017`, so leave the button out; a word it doesn't know gets `[]`. |
| `witty.reader.settings.get()`, `.save(values)` | `{ values }`, `{}`: the reader settings of this person, **shared by every reader module** (not one set per module), at most 16 KB written out. `save` replaces what was kept. |
| `witty.reader.report(level, message, detail)` | `{}`: a line for the host's log. `level` is `error`, `warn` or `info`; `message` is at most 200 characters and fixed text, such as "a chapter could not be loaded": **never book text, never an address** (it has a ticket in it). `detail` is `{ stack?, page? }`. |

Limits: at most 10,000 annotations per person and book, and an annotation's `data` (ink) at most 256 KB written out. A call that would go over is `WM4018` (too many) or refused by the bridge (too big), and changes nothing.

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

`sdk/ts/reader.js` (copy it next to `witty.js`) builds the object WittyInk's readers were written against, from these calls:

```js
import { connect } from './witty.js'
import { readerHost } from './witty-reader.js'
const host = await readerHost(await connect())
```

`host` has `key`, `book`, `format`, `reading`, `start`, `saveProgress`, `annotations`, `pdf`, `comic`, `epub`, `define`, `toast`, `close`, `report` and `settings` as `ReaderHost` did, with these differences:

- **`comic.pageUrl(n)` and `epub.chapterUrl(path)` answer a promise.** Addresses run out and are made per page, so the kit keeps each one for 8 minutes and asks only once at a time; a reader writes `await host.comic.pageUrl(n)`, or draws a page when its promise settles.
- `epub.chapterHtml(path)` is new: the chapter's HTML, to put in a shadow root (see "Loading a chapter"). It asks again once if the address ran out.
- `pdf` has only `url`; `wasmUrl` and `iccUrl` are the reader's own files.
- `settings.get` answers at once, from what the kit read when it was made. `settings.save(module, values)` merges. The `module` argument isn't used: the settings are shared.
- `define` is only there when the host has a dictionary.

`witty dev` and WittyStudio run a made-up library of one book of each format (a comic of five pictures drawn by code, a PDF of a few hundred bytes, an EPUB of two chapters), and the Views page has a list, "Open as a reader for", for a view that `extends.readers` names. Annotations, progress, settings and reports are kept for the people of the test host, so a reader can be tried all the way. The test host's chapter sanitiser is a few lines for its own made-up chapters; a real host's is stricter.
