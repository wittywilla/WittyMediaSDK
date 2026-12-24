# A module in an app, without a server

Every module also works inside an app on a person's own computer, over their own files and folders. The app has the
window. The crate **`witty-app`** runs the module in it and stands in for the server; it has no window, and depends on
neither the server nor the apps.

```bash
witty app                                # try your module that way: it opens in your browser
witty app letter.txt --data ./try        # open a file, and keep the app's things in a folder of your own
```

`witty app` is for whoever makes a module. The app people get draws with the shared window, drawing and text crates of
the WittyMediaServer apps, has a repository of its own, and is packaged there with everything in it.

## What a module needs for it

Nothing. The same package, the same code and the same screens run in an app and on a server.

- **Its server-drawn pages work.** The pages of `screens.json`, with their sources and commands, are drawn by the app
  itself with the renderer every app shares. So do their links, forms, uploads, menus, filters, tabs, controls that are
  kept as they are changed, and lists that are fetched a page at a time.
- **Pages and views lead to each other.** A page opens a view (`/view/<name>`, `/play/<item>`, `/read/<item>`), and a
  view opens a page or another view with `navigate`.
- **Files open straight from the disk:** those `extends.scan.extensions` lists, and those `extends.readers` has the
  formats of. The identify and describe hooks are asked about that one file. Nothing else is scanned.
- **What only a server can do isn't shown.** A button, a row, a choice or a menu entry for another module's command, a
  server's own command or one of its screens is left out of the page, and a condition on a `tool` holds when the app
  brings that program. Parental limits and permissions are a server's, and fail closed there as before.
- **It works offline, and the app uploads nothing.** What the module itself asks of the network is what its manifest's
  `network` permission names, as on a server.

## The crate

```rust
use witty_app::{App, Door, Event, Lock, Look, Refused, Seen, Setup, hand_over};

let setup = Setup::open(&module_folder, None)?;             // its programs are in bin/<platform>/
let mut lock = match Lock::take(&setup.data) {              // one app at a time over one folder
    Ok(lock) => lock,
    Err(Refused::Running) => return hand_over(&setup.data, &files),
    Err(Refused::Io(why)) => return Err(why.to_string()),
};
let app = App::start(setup)?;                               // in a tokio runtime
let handed = app.clone();
lock.listen(move |files| rt.block_on(async { handed.hand(files) }))?;

let look = Look { width: 1280.0, height: 800.0, text_scale: 1.0, ..Look::default() };
let route = app.open(Path::new("letter.txt")).await?;       // or "/" for the first page
let place = app.visit(&route, &look).await?;
place.draw(&look, &Seen::default(), &mut fonts, |d| paint(&d.frame, &d.page, &d.dock));
let done = place.act(&look, &action, node).await;           // then do what `done` says, and draw again
app.stop().await;
```

| | |
|---|---|
| `Setup::open(dir, data)`, `Setup::with(…)` | A module in a folder, or one whose programs are elsewhere. `tools` names the folder of programs the app brings (`tool:ffmpeg`), `name` is what the app is called, and `env` adds variables to the module's own processes. `App::start` refuses the host's own: `WITTY_*`, `LD_*`, `DYLD_*`, `*_PROXY`, `PATH`, `HOME` and the like |
| `App::start(setup)`, `stop()` | Starts the module, and stops it with everything written |
| `App::visit(route, look)`, `visit_over(place, …)` | Opens a [place](#places): the next one, or a layer over another |
| `App::open(file)` | Opens a file from the disk with no library, and gives its route |
| `App::hand(list)` | The same for what the system or another start of the app hands over: each comes as `Event::Go`, or a note saying why not |
| `App::play(what, at)`, `played(stream, at, ended)`, `stopped(stream)` | What the [app's own player](#playing) plays next, how far it is, and that it let go |
| `App::events()` | What happens: `Go`, `Note`, `Scan`, `Changed`, `Live`, `Look`, `Settings`, `Closed` and `Quit`. It costs nothing while nothing happens |
| `App::get(address, headers)` | The bytes of a picture or a stream a page names (`/api/app/picture/…`, `/api/v2/modules/…`) |
| `App::socket(operation, path, query)` | [A socket](#sockets) to one of the module's routes, for an app that draws the module itself |
| `App::folders()`, `add_folder(…)` | The folders the module scans, for a module that has libraries |
| `App::entries()`, `entry(item)` | [What is in the folders](#more-than-one-module), as plain data |
| `App::export()`, `import(kept)` | [What is kept](#what-is-kept), to move it |
| `App::absent()` | What the module does on a server and can't do here, for a page that says so |
| `Door::open(app, web)`, `view(route)`, `address()` | The module's views at an address of this computer, and the whole app as a page for a browser |
| `Lock::take(data)`, `listen(…)`, `hand_over(data, list)` | One app at a time |

`crates/witty-app/examples/letters` is a whole one with no window: it runs a small module, opens one file and writes the
scene of its page (`cargo run -p witty-app --example letters -- day.letter scene.json`).

### Places

A `Place` is a page or a view that is open. Keep it to come back to: what was typed, chosen and fetched is still there.

- `menu()`, `title()`, `route()` and `document()` say what it is; `view()` says which view, for one that is a view.
- `draw(look, seen, measure, paint)` lays it out and gives `paint` a `Drawn`: the scenes (`witty_screens::scene::Scene`) of
  the page, of the frame with the menu, and of the dock. `seen` is how far it is scrolled and what is open in the frame,
  and `measure` is the app's own fonts. `Drawn::does(stop)` says what a stop without an action is for.
- `step(…)` says where focus goes with an arrow key or a controller, and `pick(…)` what selecting a stop of the frame does.
- `act(look, action, node)`, `submit(look, form)`, `set(look, node, value)` and `upload(look, action, node, name, type, bytes)`
  do what was selected, sent, changed or chosen. They never fail: each gives a `Done` with what is left for the app
  (`go`, `close`, `back`, `note`, `web`, `copy`, `download`, `play`, `letters`, `choices`, or `wrong` when a form has
  mistakes, which are then on the page).
- `param(look, …)`, `more(node, url)` and `jump(look, list, letter)` filter and sort, fetch the rest of a list, and go to a letter.
- `fit(look)` asks for the page again when the window became another kind of window, and `again(look)` when an event says
  `Changed`. What is being typed stays.
- `tick(look)` asks again for the live sections that are due and in the window, and gives in `asks` what countdowns that ran out
  ask for: do each with `act`. Call it when `Drawn::next` says, in seconds; on `Event::Live`, which says that something a live
  section follows has happened; and as a hidden window is shown again. Then draw. Where `next` is none the page needs no
  timer, and a hidden window has none either. How long ago the page came is counted here, never by the app.
- `key(focused, key)` gives what a key does here (`red`, `green`, `yellow`, `blue`, `play`, `info`, `menu`), for `act`. None: the
  page says nothing of it.

`draw`, `step`, `pick` and `key` ask the module nothing, so they are for every frame. The others are `async` and wait for it.

### Sockets

`App::socket` opens a route that says `x-witty-socket`, as a view does with `witty.socket`, with no view and no address.

```rust
let mut socket = app.socket("play", [("id".into(), "7".into())].into(), BTreeMap::new()).await?;
socket.send("ready").await?;                                // text, or bytes from a Vec<u8> or Bytes
while let Some(message) = socket.next().await {             // Message::Text or Message::Binary
    show(message);
}
let why = socket.closed();                                  // the code and words a view would get
```

- It is held to what a view's is: 1 MB a message, 64 open at once, the route's `x-witty-auth` and the parental switches, also
  while it is open. A message over the limit closes it (1009, `WM5008`).
- Dropping it closes it. `split()` gives the two ends to two tasks. A module that answers has to be read while it is sent to:
  only a few messages wait on each side.

### Playing

The app has one player, for what the module gives a stream of and no view: a page's `play` action, a queue, or an item or a key
the module answers `playOpen` for. A module's view for an item is a place to go to, as before.

- `Done::play` is what to play: `stream` (`witty_screens::Stream`), and the `queue` with `start` when it is in one. A shuffled queue
  comes in the order it plays.
  `App::get` gives the bytes of its addresses.
- At the end, and for Next and Previous, comes the one beside it in the queue, else the stream's `next` or `previous`. One that is
  a stream plays as it is; an item of a queue goes to `App::play_in` with the whole queue, and anything else to `App::play`. Each
  gives a `Done` again.
- A queue may hold items that a view of the module's plays or shows: then `Done::go` leads there. Say `App::closed(route)` when that
  place closes, by itself or by the person. When its item is finished the answer is the next of the queue; when it isn't, the
  queue stops and waits. `App::queue()` and `Event::Queue` say what waits, `App::go_on()` goes on with it from where it was left,
  `App::forget_queue()` lets it go, and `App::keep_queue()` is for a player that was closed before the end of its queue.
- `renew` gives the whole stream again with fresh addresses: get it `RENEW_BEFORE_SEC` before `ttl` runs out, or when an address is
  refused, and go on where it was. `now_playing` gives the title, subtitle and picture of now: get it every `NOW_PLAYING_SEC`.
- `App::played` every ten seconds or so, on a pause and at the end keeps where the person is, for what says `keep`. `App::stopped`
  when the player closes or plays something else ends the session.
- `Place::plays()` is what a place plays as it opens: a file with no view for it but a stream. Do it with `act`.

### Guides

`Place::key` does what a page gives the colour keys, Play, Info and Menu. In a guide, `GuideMove::of_key` says which way a key goes and
`Place::guide` where that leads: another row to focus, with where the page is scrolled to, or an action that brings another time. When
it gives nothing, the key does what it usually does.

| Key | In a guide |
| --- | --- |
| Page up, Page down, Channel up, Channel down | As many rows as the window shows |
| Home, End | The first and the last row |
| Shift with Left or Right, Rewind, Fast forward | The time before and after |
| Shift with Page up or Page down, Previous track, Next track | The same time a day before and after |
| Shift with Home, Guide | Now |

### Books

A module that takes books apart (`book: true` on its reader) needs no web view: the app draws the pages itself, with the fonts and
colours of everything else. `Place::book()` gives a `Book`, or nothing when the module only has its view.

- `title()`, `contents()`, `len()`, `right_to_left()`, `place()` (the pages or chapters behind the person, with how far into this
  one, and how many there are) and `sheet()` (the page of the chapter) say what it is and where the person is.
- `draw(look, measure, paint)` lays out the page for the window and gives its scene. `App::get` gives the pictures it names. A link
  is a stop: `book.follow` with `to` is for `follow`, and one of the kind `external` is for the person's browser.
- `turn(Next | Back | First | Last)`, `go(place)`, `follow(to)`, `search(words)` and `show(hit)` move, and each keeps the place where
  the module's own view keeps it. `turn` goes by the page as it was last drawn.
- `marks()` are the bookmarks, highlights and handwriting the module keeps, when it has the operations `listAnnotations`,
  `addAnnotation`, `updateAnnotation` and `removeAnnotation` (`keeps_marks()`). `toggle_bookmark()`, `select(from, to, measure)` with
  `highlight(color, note)`, `change_mark`, `remove_mark`, `show_mark` and `highlight_at` work with them. `draw` paints highlights and
  what is selected.
- `strokes(measure)` is the handwriting of the page in points of the window, for the app to draw over it, and `write(stroke, measure)`
  keeps a line. It is kept as the module's view keeps it, in heights of the text or points of the page, so it moves with the words.
  A page takes it when `reader.info` says its `sizes` (`takes_ink()`).

- `Look.books` is the person's own choice of letters, margins and space between lines (`BookStyle`). An app keeps it once, for every
  module it runs. Pages that are pictures only get an edge when the margins are wide.
- **The book's own letters.** `Letters::Own`, shown as "Book's own", sets the text in the families the book's styles name. Offer it
  when `own_letters()`: the chapters opened so far brought at least one font that can be used (a cover without styles brings none). A
  book without fonts is then set as in a printed one. Of the styles only `@font-face` (`font-family`, `src`, `font-weight`,
  `font-style`) and the `font-family`, `font-weight` and `font-style` of `element`, `.class`, `element.class`, `body` and `html`,
  comma lists of these and `style` attributes are read. Everything else is passed over, and with any other choice of letters all of it.
  - A font is fetched only from the book (`wkres:` paths, through the module's `readerChapter`), and lent to
    `witty_text` under a private family until the book closes.
  - TrueType, OpenType and WOFF are read. Not WOFF2, collections, CFF2, coloured or bitmap letters, a font with a letter
    whose shape can't be drawn, or fonts an EPUB obfuscates. At most
    16 files of 4 MB each, 24 MB in all, per book. A font that is broken, too large or missing leaves the usual letters, and a letter
    a book's font hasn't comes from the app's own.
  - The scene names such letters `Family::Book(n)`. `witty_paint` and `witty_text` draw them; a painter of its own has
    `Family::font()` (`Witty Serif`) in their place.
- `reads_aloud()` says whether it has words to read. `sentence()` gives the one to begin with (what is selected, else the first of the
  page), `beside(sentence, after)` the next or the one before, and `say(sentence)` marks it, turns to it and keeps the place. The app has
  the voice: these make no sound. `Sentence::language` and `Book::language()` are what the chapter says. A PDF has no words here, as no call gives them.

### Books of a server

With the feature `server`, `witty_app::server` reads the books of the person's own WittyMediaServer, by its client API (`/api/v2`).

- `find(address)` gives a `Known`, which the app keeps with its other things. It has the server's key, so show its `fingerprint` and let the
  person say whether the server is theirs. `Known::pair` gives the code to show, and `Known::claim` says every three seconds
  whether it was approved. The app never asks for a password.
- The `Token` goes in the system's store for secrets with `Keys`, and nowhere else. When the store refuses it, the sign-in lasts as long as
  the app runs. It is sent only to a machine that has just proved that it has the key, and unencrypted only on the person's own network.
- `Server::books`, `about` and `picture` fill the pages. `copy` and `fetch` bring a book here, going on where a download stopped.
- `renew` says until when each copy may be read. One that is `Gone` has to be deleted, and one that ran out may not be opened until the server
  was asked. `reached` and `reach` read and keep the place.

The server's API doesn't say when a place was kept, so two devices that both read on can't be put in order. Neither does a list of its
books say who wrote one, or which file it is: `about` does, one book at a time.

### More than one module

An `App` runs one module. An app that needs several, such as one that reads books, comics and papers, starts one `App` for each, with a
data folder of its own, and asks each in turn to `open` a file: what a module doesn't open is 415. `App::entries()` gives what each
found in the folders, with its author, series, cover and how far the person got, so the app shows them on one shelf. `add_folder` and
`remove_folder` of each keep them on the same folders.

### Views

A view is a web page, so the app shows it in a web view at `door.view(&place.route())`. The page there has the view and
nothing else, and answers everything the view asks. Where the view leads comes as `Event::Go`, and `Event::Closed` when it is done.

The door listens on `127.0.0.1` at a free port. An address it gives works once, within ten minutes, and becomes a cookie;
every other request needs that cookie, the right host name (else 421) and, to change anything, the page's own origin (else 401).

### The app's own pages

`/settings` and the pages behind it are the app's: its folders, the module's `settings.json` (what each person sets and
what an administrator does, as the one person of an app is both), and how it looks. A module that scans folders starts
with a page that asks for them, at `/`. A module with no folder kinds starts at its own first page.

### Its folder

Everything is in one folder: `%APPDATA%\<name>` on Windows, `~/Library/Application Support/<name>` on macOS and
`$XDG_DATA_HOME/<module id>` (`~/.local/share/<module id>`) on Linux. `Setup`'s `data` or `WITTY_APP_DATA` names another.

| In it | What it is |
|---|---|
| `app.json` | The folders and how the app looks |
| `module/` | `data/`, which is the module's own folder, and `host.json`, what the host keeps for it: settings, the store, secrets and progress |
| `places.json`, `views.json` | Where the person stopped in each book, and what views keep with `storage` |
| `files.json` | Which file each item is, and what was imported for files that aren't here yet |
| `running.lock`, `running.json` | The lock, and where the next start hands over. Only the person can read the second |

One app has the folder at a time. The system lets go of the lock however the app ends. The next start sends one line
with a secret from `running.json` to the first, on this computer only.

## What is kept

What a person keeps can move between an app and a server, or to another computer. It is one JSON document, version 1:

```json
{
  "format": "witty-kept",
  "version": 1,
  "module": { "id": "letters", "version": "0.1.0" },
  "made": "2026-01-02T03:04:05Z",
  "items": [
    {
      "file": { "name": "day.letter", "size": 48213, "print": "9f2c…" },
      "progress": { "position": 754.2, "done": false, "at": "2026-01-02T03:00:00Z" },
      "place": { "position": 12, "total": 40, "at": "2026-01-02T03:00:00Z" },
      "bookmarks": [{ "id": "b1", "at": "2026-01-01T10:00:00Z", "place": "chapter-3", "title": "The harbour" }],
      "notes": [{ "id": "n1", "at": "2026-01-01T10:05:00Z", "place": "chapter-3", "quote": "a fine day", "text": "Check the date", "colour": "yellow" }],
      "saves": [{ "id": "s1", "at": "2026-01-01T11:00:00Z", "title": "Slot 1", "type": "application/octet-stream", "data": "<base64>" }]
    }
  ]
}
```

- **`file`** says which file it is about by what is in it, so it is found again after it was moved or renamed. `print` is the
  SHA-256, in lower-case hex, of the file's size as eight bytes (the lowest first), its first 64 KiB and its last 64 KiB; of a
  file of up to 128 KiB, of the size and the whole file. `name` and `size` are for people, and to look for it faster. An item of
  several files goes by its first one.
- **`progress`** is what `putHistory` records, in seconds. **`place`** is where a reader stopped, in the reader's own count.
- **`bookmarks`, `notes` and `saves`** are the module's, which alone knows what a `place` is. Each has an `id` that stays the
  same and `at`, when it was last changed. A module may add fields of its own, and leaves those it doesn't know alone.
- **Times** are RFC 3339. Everything but `file` may be left out.

**Taking it in:** of `progress` and `place` the newer stays, and what has no `at` is taken only where there is nothing. What is about a
file that isn't here waits, and is there as the file is opened or scanned. Settings, secrets and signed-in accounts are never in it.

**For a module that keeps bookmarks, notes or saves:** give two routes in its `routes` document, and `App::export` and
`App::import` include them. `App::exports_notes` says whether it does, so an app can say what is left out.

- operation `exportKept`, a `GET`: answers `{"items": {"<item id>": {"bookmarks": […], "notes": […], "saves": […]}}}` for the person who asks;
- operation `importKept`, a `POST` with the same body: joins them with its own by `id`, and the newer `at` stays. It may be
  asked with the same things twice.

```rust
std::fs::write("mine.json", serde_json::to_vec_pretty(&app.export().await?)?)?;
let taken = other.import(serde_json::from_slice(&std::fs::read("mine.json")?)?).await?;
println!("{} files, and {} that aren't here yet", taken.items, taken.waiting);
```

## The crates under it

The rest of this page is for a program that puts a module into a page of its own.

- **`witty-host`** runs the module and answers the whole Host API, with the person's own folders as its libraries
  and the people the app says;
- **`witty-viewhost`** serves the module's views, answers what they ask of the host, and makes the addresses they
  open;
- **`witty_manifest::check_with`** checks the module without its built views, for an app that builds them later.

`WittyHost::open_file(path)` opens one file with no library, as `App::open` does.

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
