# Changelog

What changed in WittyMediaSDK (WittyModule before), newest first. What changed before it had a repository of its own is in the
[WittyMediaServer changelog](https://github.com/wittywilla/WittyMediaServer/blob/master/CHANGELOG.md).

## 0.10.0-alpha (not released)

- **A title's page shows its whole name.** It was cut at 80 characters on phones and televisions; it wraps now.
- **A special episode says so**: "Specials, episode 1" where pages and cards said "S0 E1" (the new word `special`).
- **The settings menu says "Licenses"**, in American spelling (`settingsMenu.json`).
- **`witty test` no longer fails a module for what isn't there.** A route that asked the host for another module's feature, and
  then answers with an error its document lists, is named and not failed. The three people it tries a module as have account
  numbers for ids, as on a server, and every sample event is as the Host API describes it.
- **A module's settings keep their order.** Split into the server's and each person's, they were shuffled.
- **Controllers and number pads on Apple systems.** Apple TV and Vision Pro hear Y, the bumpers and the triggers in menus, and
  a keyboard's number pad and Menu key work on all of them.
- **Packages no longer say who built them.** Release programs made with `witty pack` held the folders of the computer that built
  them, a person's user name included. They are neutral names now, in C and C++ parts too, also of a
  process that a build command makes (`CARGO_ENCODED_RUSTFLAGS`, `CFLAGS` and `CXXFLAGS` are set for it), and a
  package with a file that still names the home folder is not made (WM6031).
- **A room on Windows that doesn't draw has a desktop of its own**, also where somebody is signed in.
- **The settings menu's Modules group is the one place for modules** (`settingsMenu.json`): "All modules" is its one row, and an
  app adds under it one row for each installed module that has settings or pages. The rows for Live TV and tuners, consoles and
  cores, game PCs, game settings, controllers, WittyRigs, module settings and module channels are gone.
- **A guide can say what each program is about in its cells** (`descriptions`), and keep the words beside its preview to the main
  facts (`previewDetails`: `short`). Every look has the same words now: the episode, or the time where it has no name.
- **A guide's rows are as high in every look**, and its channels' column as wide: the size chosen says it (at a desk 48, 60 or 72
  points, and 232). A compact row is one line. On a television rows are never made lower to fit one more.
- **Many sandboxed programs can start at once under a Windows service.** One start could undo what another had just been given,
  so a program now and then ended as it began. A service that has made many rooms doesn't run out of place for them either.
- **A host can look at a module's files before each start** (`witty-hostkit`, `Config::before`), and keep it from starting.
- **A room on Windows reads none of the computer's settings**, so what runs in it isn't told whose computer it is on. Windows'
  sockets and graphics don't start there, and a library with a manifest of its own isn't loaded. A room with the graphics card
  is as it was. `witty-sandbox` has `Sandbox::reads_settings` for it.
- **A room on Windows can't make a socket.** It is a less privileged AppContainer now: no connection, no port of its own, no
  packet and no name looked up, not even on this computer. Each program is checked before its first step, and ended if its
  sandbox isn't whole. A room with the graphics card is as it was. A module with a sandbox isn't started where the Windows
  Defender Firewall service is off.
- **A room on Windows isn't told the host's folder for temporary files.**
- **A room is held to its processor time and its threads on every system.** `cpu` and `threads` of a room in `witty.json` say
  the most, and a start may ask for less. The host looks several times a second and ends a room that is over: `room.ended` says
  `processor` or `threads`. Without a word a room has 512 threads and 8 cores, and never all of the computer's.
- **A single small controller plays on an iPhone, an iPad and a Vision Pro**, as it did on an Apple TV, with all its
  buttons.
- **A program a room runs can open shared libraries on Linux** (`"loadsLibraries": true` in its build entry). `witty pack` built
  a game runner that could load no core there.
- **A page says when a profile's time for playing is over**, in a notice at its top (`screenTime`).
- **A games world has the time at the top on a phone and a tablet**, with room for how full the device is after it.
- **The spine of a game's case is lettered:** its name runs up it, the console is at its foot and a favourite has a star.
- **A row with `detail` shows its panel:** the focused card's title, subtitle and actions under the row. `Page::focused`
  now answers whether the page is to be drawn again for it.
- **A PlayStation controller's touchpad is read on Apple's systems** (`Held::touchpad`), for a game's touch screen.
- **A room with the graphics card has no way to the network on macOS either**, so the server starts it. It draws there with
  OpenGL and Metal. Encoding video stays with the server.
- **Home and Search are never under More**, in any look, window, text size or language. Where room is short they are icons, and
  what folds goes from the right. More has the icon of the page that is open under it.
- **An upright or square picture in a wide card is shown whole**, on the card's own ground. It is no longer cut.
- **A phone's tabs are never cut:** they are written smaller together, and "Notifications" is "Alerts" where even that is too long.
- **A phone's list row** has a second line for a long title.
- **A television's smallest words are 24 pixels high** on a full HD panel: captions, badges and what is under a card.
- **The spotlight's words stay readable over a bright picture:** the ground behind them is darker to their end.
- **A screen reader is told the title of every page and the slide a spotlight shows:** they had the same name as the part around them, and only one of the two was told. A check looks at every page for it.
- **A module's own pages in an app have a television's layout** where the app says that it is on one (`Look::tv`).
- **A choice has an arrow** at the end of its box, unlike a field to type in.
- **The button that clears a search** is reached with a remote's arrows.
- **A book that can't be opened** says the module's own reason, such as a password, in place of a number.
- **One table for how things move**, written from the server's design tokens by `scripts/motion.py`.
- **Your devices and Video quality** are settings of adults only.
- **A television's Home shows its first row:** the spotlight is lower there, and the greeting shares its line with the button after it.
- **A title's trailers and extras:** `detail.extras` lists them with their kind, length and youngest age. Each is an item of its own, so a playout plays it as any other. The test host has them with `Options::extra`.
- **A world of its own:** a module's pages can be a full screen with their own menu, looks and background, and one way back to the server: `worlds` and `page.world`. See [WittyScreens](docs/screens/README.md#a-world-of-its-own).
- **A page's own keys:** `keys` on a page work wherever focus is, also a controller's X, Y, shoulders, Start and Select.
- **A world's `values`** reach the module's views: `theme.values`, `--v-<name>`.
- **An app of one module opens on the home of the module's world**, when its first page is in one.
- **A view knows it is in an app without a server:** `hello.app`; `navigate({ page: "folders" })` opens that app's folders.
- **Games in the form they came on:** an item's `form` and `formColour` draw its cover as a cartridge, a disc case, a tape and more, in cards of the style `case`. A game without a picture has a label with its name.
- **A game to go on with:** a Hero with the style `continue` shows the cover, its buttons and what was on the screen when it was left (`images.screen`).
- **A cover flow:** a Shelf with the layout `flow`. `Page::settle` brings it to rest at a cover after a drag.
- A guide on a phone shows its preview as a strip unless it is switched off; it was left out until someone chose it.
- **The book's own letters:** a book the app draws can be read in the fonts it brings (`Letters::Own`, offered when `Book::own_letters`).
- **A library of comics** opens on its series, with words of its own: the condition `flag: comicsOnly`.
- **An app opens a packed module** that bundles parts for several systems: `check_packed` looks for this one's alone.
- **Photos:** an item's file says the `folder` of the library it is in, and its detail when it was `taken`.
- **An icon** for notifications, a bell.
- **A page of documents** has its own words: the condition `documentsOnly`, beside `comicsOnly`.
- **Out of a view with the remote:** on a television, an arrow key a view has no use for goes back to the app (`key`), which moves the focus on.
- **Buttons in a module's page are as round as the app's:** `theme.controlRadius`, `--control-radius`.
- **Headings in a module's page have the look's own font:** `theme.headingFont`, `--heading-font`.
- **What a module writes with `tracing`** is in its log: warnings and errors, its own `info`, and lines with `cat`, a log topic, while that topic is on.
- **An app without a server** shows real titles, authors and covers for books in folders and for single files, also covers that come later.
- **A view's own fields and scroll bars are light or dark with the look:** `data-mode`, `color-scheme`.
- **Alt and the left arrow go back** in every app of the shell.
- **Key hints** name only what the keyboard or remote in use can press: the colour keys show with a remote alone.
- **A row of facts that leads somewhere** is drawn in the link colour; its component had none, which stopped debug builds.
- **Pictures in the native reader:** a book's pictures show in its text, fetched from the book as it names them.
- **Quotes in the native reader** keep a space between a heading or paragraph and the next, in bookmarks, highlights and selected words, and a selection no longer takes in a word of the next paragraph.
- **One heading:** a view with `ownHeading` is told how much room the app's own buttons take in its first row (`theme.headingEnd`, `--heading-end`).
- **A page opens** on a row itself, never on a button in it; a card without a picture shows the icon of its kind.
- **An app's folder libraries** and their titles have whole numbers for ids, as a server's have. An app's own data from before starts anew.
- **`witty check`** accepts `$name` in a source when a route of the module gives its page that name.
- **A least size for what is pressed:** an app sets `min_target` (`Comfort`, `Space`, `Window`; 44 in a headset), and every button, link, dot, tab, row and menu entry of a page and its frame is at least that high and wide.
- **A module that was idle goes on:** its token is renewed while it has nothing to ask, and when that was missed, as while the computer slept, the host that started it gives it another. A token that ran out is still good for nothing. Before, a module that asked the host nothing for 15 minutes could ask nothing more.
- **The server's name is always whole** in the frame, never ended by an ellipsis: beside it in a bar, what doesn't fit goes under More, and only then is the name drawn smaller.
- **Calmer rows:** a row or grid keeps only the room the words of its cards need, all its cards as high as each other,
  and there is one space between sections (32 on phones, 40 on tablets and desktops, 48 on television). A section that
  comes in above what is on the screen doesn't move it. A small step parts a title from the words under it.
- **Titles are whole:** a page's title has up to 3 lines on phones and tablets and 2 elsewhere, a section's up to 2, a
  size smaller where that saves a line, and more only with large letters on a small screen. Buttons and "See all" go
  under a title that leaves them no room.
- **Forms say everything whole:** a form's labels, help, choices and buttons wrap, and a field with no room beside its
  label stands under it. The card a field opens wraps too, and keeps the field above an on-screen keyboard.
- **The looks of live TV are whole:** each guide has its own cells, type, rules, focus, progress and marks. `classic`, `satellite`, `teletext` and `newspaper` have a large clock beside the picture, `bigpicture` has the picture beside the channels. `listings` is now called `newspaper`.
- **Two more looks of live TV:** `daytime`, a bright morning with orange for what is on, and `latenight`, warm words on plum. The others have finer colours, rows and columns.
- **More to choose in a guide,** in a look of one's own and over any look: `clock`, `clockSide`, `clockStyle`, `focusStyle`, `focusWidth`, `progressStyle`, `badge`, `pageNumber`, `keyColours`, `banner`, `panelOpacity`, `motionMs` and `colors.panel`.
- **One function for a look:** `guide::tv_theme` gives everything a look and a person's changes come to, also what a player draws a banner with, as a struct with a JSON form (`guideLook` in the browser).
- **More channels on the screen:** a guide that leads a page uses its whole width, its buttons, day and times are in one row, and the preview is as low as its words need. `previewBar` is `over` when it isn't set.
- **Very wide windows:** the top of a guide is in the middle and its channels show more hours, with now near the middle.
- **Which look a guide has:** the person's, the theme's, the owner's (`ownerLook`), the app look's, then modern. `tv_look` takes the four in that order.
- **A list can show what it offers:** a ListItem has `onHighlight` and `onLeave`, which run as the highlight comes and goes (`Page::on_highlight`), and `guideLook`, a small picture of a look of live TV.
- **A guide read from the right** has its live picture where its frame is, and focus starts on what is on now.
- **`cx.time_zone()` and `cx.clock()`** say how the person reads times, and an item's detail has its `overview`.
- **A module's socket in an app that draws it itself:** `App::socket` opens a route that says `x-witty-socket` with no view, and gives a `Socket` for text and bytes, held to all a view's is. A host has `WittyHost::socket_for` and `Opened::here`. A socket's route may be answered by another process of the module than the main one, and a socket ends when its switch goes off also while its view is slow to read. See [APP.md](docs/APP.md#sockets).
- **Variables for the module's own processes:** `Setup::env` and `Options::env`. The host's own are refused.
- **Controllers in web views:** a page can shake them (`vibrationActuator`, on Windows and Linux), a module's view in a frame has them when the frame is allowed `gamepad`, and so has a view opened with `WebHost::open` whose `Open::gamepad` says it asks for them. They are read only while the view is on the screen.
- **`WebHost::new` and `Library::new` take the app's name,** for the title of a view's own window.
- **The words of a page:** `reader.words` gives a view the words of a PDF's page with their places, for selecting, highlighting and reading aloud, and `Book::words` gives them to an app. The module answers them with a fifth route, `readerWords`, which it may leave out.
- **A person's clock:** `RequestContext.timeZone` and `clock` say the time zone and the 12-hour or 24-hour clock the person goes by.
- **A view plays a stream its module started:** `witty.media({ stream })`, with the `url` of `startTranscode`.
- **Pages:** a form with `sendAsIs` can be sent as it opens, `{name}` in a title is the page's own `name`, and a page beside a named menu starts under a module's status row.
- **The facet `disc`** says what kind of disc a title is on.
- **A module's described fields** always get the module's name in front, so none writes another one's.
- **A catalogue** in a folder may name a package by its path inside the folder, not only by an address.
- **A second picture** may move and be see-through: `secondVideo.moves` and `seeThrough`.
- **A view may read how the device is moved:** the feature `motion`.
- **A hidden dock** takes no room.
- **Newer devices:** `Device.platform` can be `visionos`, `firetv` (Fire TV's own system) or `headset`.
- **No red flashes in the visualizer:** the flash guard lets no saturated red reach the screen, whatever draws it. A red that is too pure moves towards rose, orange or pink, as far as it has to and as bright as it was. It says so where you add an effect of your own.
- **The visualizer goes on when its resolution changes:** trails and hills carry over to the new size, as in the web app.
- **The visualizer's flash guard has no visible tiles,** and a view may fetch its own files in every host.
- **Android: any language on the keyboard on the screen.** Composed words, emoji and Chinese, Japanese and Korean are typed into a Java class an app adds (`Typing.java`, see [docs/app](docs/app/README.md#android)). A field says what it takes with `Access::typing`, for the right keyboard and Return key, and is never under the keyboard.
- **A view may show a video on the whole screen:** its frame allows `fullscreen`.
- **witty-shell:** `open_app` starts the other app in a task of its own, and `open_link` takes `otpauth://` addresses.
- **`witty test` opens a reader with a real book:** the made-up novel, comic and paper are whole files now, for a module that takes books apart itself. A view that opens may take the focus.
- **witty-shell: `App::pressed_with`** says before each press whether it is a mouse, a finger or a pen.
- **Rooms:** `Rooms::list` says of each room since when it runs, its limits, and whether it has the graphics card or makes code. On Windows its channel opens only for the server's own account when the module is in no sandbox of the kit's.
- **`witty test` asks for every data source** of the screens files, by its short name (`source("stations", …)`), as a server does.
- **`Options::identified_as`:** a test's item has the module's own word (`moduleKind`).
- **The server's name is whole in every look:** a closed side menu shows it at the top of the page, and a phone's bar that can't hold it gives it a row of its own.
- **Who sees where photos were taken:** `Person.seesPlaces` (`cx.sees_places()`), left out when they may not.
- **`witty.controls([...])`:** any open view says which `control` actions it takes, and the media keys and the system's now-playing buttons follow it. A view that gives no answer to `stop` within 15 seconds stays open, and the app offers "Close anyway". Links out of a layer, out of a window of its own and the browser's Back ask `stop` too.
- **`witty test` opens every view** in a headless, muted browser when the computer has one, and fails one that throws, writes an error to the console or asks for a file that isn't there (`views.load`). It starts and stops the module's own programs (`programs.start`).
- **`ItemPatch.rating`:** a module rates its own items; an administrator's rating stays (`WM4069`).
- **Room for sessions:** `Options::most_sessions` bounds a `WittyHost`'s transcodes. A warm one nobody asked for yet makes room for one that is played.
- A catalogue lists `viewImageSettings`, what the settings are called whose address a module's views load pictures from. WittyStudio sends an open view its new `params` in place of opening it again. A wait after wrong passwords outlives a restart.
- **Guessing a password:** wrong passwords given to confirm something are counted for the person, and past five each has to wait longer (429 `WM2013`). A page can't put a password of its own in a command.
- **Books in an app:** letters, margins and lines of the person's own (`BookStyle`), reading aloud a sentence at a time, and a drawn cover for a book without one. With the feature `server`, `witty-app` signs in to a WittyMediaServer by code and keeps copies and places. See [APP.md](docs/APP.md#books-of-a-server).
- **An app's building blocks:** the window, scene, drawing, words, pages, web views, visualizer, credits and made-up server of WittyMediaClient are crates of this repository, under their own licence. See [docs/app](docs/app/README.md). They draw everything screens have now: pictures in one colour, shadows, placeholders that fade, logs, live sections, countdowns, `showIf` and page keys.
- **The visualizer in calm mode** fades between effects again, and no two of its controls share a key.
- **The visualizer's effects have a budget for their whole work**, loops multiplied and calls counted, the shared library's too: 60,000 steps a pixel for an effect someone adds and 250,000 for the module's own (`checkShader`, `parse_effect(_, true)`), counted again after translation. The four beats may be indexed (`iBeats[i]`).
- **`witty-visualizer-shader`:** an effect someone added becomes WGSL (`own_effect_wgsl`) in a crate of its own, so a native app needs no build tool and nothing else carries naga. It takes only an `EffectFile`, which `parse_effect` alone makes and always checks (its fields are now `info()` and `source()`); a loop's body can no longer change its counter.
- **Parental switches say what they guard:** `parental` on views, menu entries, actions, players, readers, the visualizer, settings pages and, in the screens file, pages, sources, commands, menu entries, settings and inserts, and `x-witty-parental` on routes. The host refuses before the module is asked; `witty check` has `WM1095` to `WM1097`; new refusal `WM2012`. The module's runtime refuses the same things by the same reading of its files, and a socket or stream that is open ends when its switch goes off.
- **Modules for every system the server runs on:** `linux-armv7`, `linux-x86` and `freebsd-x64` join the six platforms, for `witty pack`, `bundled` lists, `native.json` and the shared workflows (which take `platforms` to pack fewer).
- **Stopping a view:** a view answers `control` with `'refused'` when it can't do it now, and has 15 seconds for `stop`. An app asks `stop` before it closes a view, and never closes one that is still saving unless the person says so.
- **Where a device came in:** `RequestContext.reached` and `cx.reached()`, on requests and sockets.
- **Transcoding for discs:** `media` with `route` reads the media's bytes from a route of the module (WM4063), and `warm` makes the first segment at once.
- **An item's kind:** `updateItem` takes `kind`, one of those `extends.scan.itemKinds` lists (WM4064, WM4065).
- **A person's limits:** `Person.channelsOff` (`library`, `tuner`), and `getUserLimits` with the limits alone, for jobs and streams that run on. `cx.limits_of()` treats no answer as every limit. `transcode.ended` is sent for live streams too, as its text now says.
- **Actions that need the password:** a page command says `reauth: true` and a route `x-witty-confirm`. The app asks, the server checks, and the module and the view never have the password. Without it the answer is 403 WM4062 and the module isn't called; before, it was called with `cx.confirmed()` false.
- **What a host can do:** `hello` has `can` (`cast`, `share`, `people`) for modules and views, and `witty.can()` asks it.
- **The SDKs live in WittyMediaSDK.** The address is said once, in the workspace's Cargo.toml; templates and `witty new` take it from there.
- **Larger modules:** a module's screens may have 96 pages, 256 commands and 128 data sources, not 32, 64 and 64, and a store lists every page (`limits::MODULE_PAGES`, `MODULE_COMMANDS` and `MODULE_SOURCES` in `witty-screens`). A screens file over 1 MB is refused by `witty check` (SD1020) and by `WittyHost` (WM5015), as a server does.
- **The guide follows the theme:** without a look of the person's own it takes the chosen theme's `tvTheme`, and was always modern before. `tv_look` (`tvLook` in the browser) says it for everything that shows channels.
- **A smaller frame for the browser:** 326,683 bytes with gzip, not 576,769. It carries only the parts of the catalogue it reads, and no names of functions (`--keep-names` keeps them). `Frame.normalise` is in the `--golden` package only.
- **Play all says what to play:** `queue.play` is sent a music library's number from the page `library`, `collection-<n>` from a list's page and an album's or an artist's number from theirs. The buttons come once the server serves it.
- **Packing:** `witty pack` takes the file `extends.diagnose.options` names.
- **Tables, logs, progress, codes and countdowns:** `Table`, `LogView`, `Progress`, `Code` and `Countdown`, each from a source or written on the page. See [admin-screens.md](docs/screens/admin-screens.md).
- **Live sections:** a section's `live` asks for it again every so many seconds or at an event, with a Pause button when it is `pausable`; a source's `refreshSec` does the same, and a command's answer can ask for faster rereads for a while. `meta.refreshSec`, which reread a whole page, is gone.
- **Sections that follow a switch:** `showIf` on a section, and `keep` for a control the page holds without saving it.
- **Groups and repeats:** a Grid puts headings above its items' groups, and a section repeats over the items of a source.
- **A page for a module's own kind of library:** `match.libraryKind` takes the kinds in `extends.scan.libraryKinds`, and such a library opens that page.
- **Long text in a form:** a field with `multiline` holds up to 262,144 characters, and so may a module's setting. An upload's `accept` takes types and endings.
- **Links keep `of` and `tab`:** a page opens about a thing and at a tab, and what it links to on itself does too.
- **`kinds` on a module's button:** it is only on titles of those kinds.
- **The guide:** `keys` for the colour keys, Play and others on the grid and the key legend; Play plays the highlighted row; `description` and `rating` on a programme; `accent` on a channel's row; logos in one colour, on a plate or drawn from the name, with `showNames`; sets of channels above it; moves by a page or a day. The small player over it can be dragged, or moved with the arrow keys.
- **Settings:** menu rows for general, tasks, language and formats, and `moduleSettings`, which opens a module's own settings from its pages.
- **Playing a stream from a page:** a `play` action's stream takes a subtitle, a picture, where it begins, whose history it is, what is on now, a fresh address before the old one runs out and sending to another device, and a queue of them. A module's own `key` plays through `playOpen`. See [admin-screens.md](docs/screens/admin-screens.md#actions).
- **A module's view gets the page's parameters:** `tab`, `of` and whatever else the page was opened with.
- **Motion, elevation and loading** are the catalogue's `theme`, the same in every app, and still for who asks for less motion.
- **Items say whose they are:** `module` and `moduleKind` on an item, a module's own word such as `cd` in `Identified.moduleKind` and `LibraryEntry.moduleKind`, and filters and counts by both in `listItems` and `listFacets`. `kind` stays the closed list.
- **Collections and limits:** `collections` lists only the ones an item is in itself, and another person's private one never. On a call for a person, items over their age limit are left out, and a rating the host doesn't know counts as over it.
- **Backup, restore, export and removal:** `lifecycleBackedUp` and `lifecycleRestoring` join the lifecycle calls, and [the order of them all](docs/EXTENSION-POINTS.md#backup-restore-export-and-removal) is written down. `WittyHost` does each one, and what fails leaves the data as it was.
- **Why a module can't do something now:** `witty::Failure` says it is busy (WM4053, with `retryAfter`), off (WM4054), not set up (WM4055) or lacks something (WM4056). A busy job runs again after the time it says, and an event waits.
- **Log topics:** a log line names one of `declares.logTopics` in `topic`, with `witty::log`. A module is told which are on when it starts and when that changes (`setLogTopics`).
- **Pictures and discs:** `hdr` keeps high dynamic range or maps it to normal, and `secondAudio` and `secondVideo` add a disc's commentary or picture in picture. A host that can't says so (WM4061).
- **`copyVideo` is answered for:** `videoCopied`, and `videoNotCopied` with the reason.
- **Playing without a page:** an `extends.players` entry with `open: true` and the call `playOpen` play an item, a station or a live address in the app's own player, with next and previous, and where the person stopped. `changeSession` changes the title, subtitle and picture while it plays. `witty.play` takes `key`, and `title`, `subtitle` and `live` for a stream. (WM1090, WM4058)
- **Picture hosts the owner chooses:** `views.<name>.imageSettings` names the settings whose https address a view may load pictures from. (WM1091, WM4057)
- **Containers:** the capability `containers` lists the images a module runs, and `getContainerEngine` says whether an engine is there. The host never installs one. (WM1092)
- **Scans:** `total` in a scan's progress, `scanDescribe` always comes after identify, and a year of 0 means none.
- **A written file as an entry's file:** `LibraryEntry.file` makes a downloaded episode the file of the item it belongs to. (WM4059)
- **Whose limits changed:** the event `user.limits.changed`, for modules with `users.read`, names the person and nothing else, so a running stream is checked again at once.
- **All a player needs of a stream:** `Playing` has `at`, `item` (whose history it is), `nowPlaying`, `ttl` with `renew`, `cast`, `muted` and a `queue` with `start`, by the names a page's `play` action has. `witty.cast` takes `key`.
- **A written file's rating:** `putLibraryFile` takes `ratingSystem` and `rating`, so a file's item is never seen by a profile it isn't for.
- **Files a person adds:** in a call for a person, `putLibraryFile` writes into any library they may add to (`Library.mayAdd`).
- **`witty.share`** opens the app's share dialog for an item or several.
- **A view opened again** while it is open hears `witty.on('params', …)`; the page isn't loaded again.
- **Address templates:** the settings format `address-template` holds a map's tile address with `{z}`, `{x}`, `{y}` and an optional `{s:a,b,c}`, and works in `imageSettings`. `tileAddress` in `bridge.js` fills one in. (WM1093)
- **Whether a stream still runs:** `getTranscode`, for a module's own sessions.
- **WM1042** takes a `vcruntime*.dll` or `msvcp*.dll` that is bundled in the importing file's own folder, and no longer asks about `ucrtbase.dll` and `api-ms-win-crt-*.dll`, which Windows 10 has.
- **What is next, over the credits:** `PlayoutEntry.squeeze` shrinks the picture over an item's credits and announces what follows.
- **Books drawn by the app:** `witty_app::Book` turns a book, comic or paper into scenes with no web view, with contents, search,
  bookmarks, highlights and handwriting, and `App::entries` gives what several modules found for one shelf. `reader.info` may say
  `title`, `author` and the `sizes` of pages. Text in a scene can lean (`italic`).
- **An API document may say more:** `const`, `title`, `readOnly`, `writeOnly`, `deprecated`, `allOf` of one schema, and a schema that
  may be null (`anyOf` or `oneOf` with `null`, or `null` in `type`). Settings and other schemas may use `dependentRequired`.
- **A file opened on its own is described:** `scanDescribe` can ask for the item, so its title and cover are there.
- **`witty::web`** has `DefaultBodyLimit`, for a route that takes a larger file.
- **Every module also works inside an app, without a server** ([docs/APP.md](docs/APP.md)): the new `witty-app` crate runs
  one with no window of its own, and gives the app its menu, its pages as scenes with links, commands, forms, uploads and
  paging answered, the addresses of its views, and what happens. What only a server can do is left out of the pages.
  Live sections are reread on their own (`Place::tick`), countdowns run, a page's own keys work (`Place::key`), and streams,
  queues and what `playOpen` answers play in the app's own player (`App::play`).
- **Files open straight from the disk** in such an app (`App::open`, `WittyHost::open_file`), with no library and no scan.
- **What a person keeps can move:** progress, places in books, bookmarks, notes and saves have one documented format, by
  what is in a file. A module takes part with the operations `exportKept` and `importKept`.
- `witty app` tries a module that way in the browser.
- `witty-host` runs a module as an app does: `Options::as_app` has nothing made up (no libraries before a
  folder is added, no drawn pictures, 501 with WM3001 for `transcode` and `stats.read`), `Options::tools` names
  the folder of programs an app brings, `Readers::kept` keeps where people stopped in a file, `WittyHost::heard`
  gives the events the host sends, and a reader view opens the books of a folder library.
- `witty-viewhost`: `ViewHost::kept` keeps what views store in a file, and a book's file is sent a piece at a time.
- **Modules run in a sandbox on Windows:** the new `witty-sandbox` crate puts a process in an AppContainer with only its own folders, no network but its egress proxy, and no programs unless it may start them. `witty-hostkit` starts a process in it with `Config::sandbox`, and `contained::listen` makes the pipes only that module can open. See [docs/SANDBOX.md](docs/SANDBOX.md).
- **And on Linux and macOS:** the same crate and interface, with namespaces, Landlock and seccomp on Linux and Seatbelt on macOS. Nothing is installed and nothing needs root. `Sandbox::layers` says what this system enforces, and a sandbox that lacks a layer isn't started unless the host says `Sandbox::without` it. What a module can write, it can't run.
- **A failed section says why:** a source that fails with `SourceError::Said` has its words shown in place of "This couldn't be loaded.", in the document as the section's `emptyText`.
- **Buttons modules add to a title:** a title's `actions` follow DetailHeader's own buttons, at most 12 of them, and may have an `icon`.
- **Release channels and dated versions** ([SPEC.md](docs/SPEC.md#names-and-versions)): nightly, testing, alpha, beta and stable.
  - Testing and nightly builds have a date for a version (`2026.12.22-testing.1`) and a `line`, the release they lead to (WM1083, WM1084). `witty_manifest::release` reads and compares versions, and decides about an update and a change of channel.
  - `data.migratesFrom` says the oldest format a version brings up to date (WM1085).
  - A catalogue lists each version's `channel`, `line` and `data`, and a module's `icon` and `screenshots` (new in the manifest, WM1086), taken from the package. They come from the newest version on the steadiest channel.
  - Changing the channel may install a lower number. A build that can't open the data (WM6023) or isn't on the channel (WM6024) is refused.
  - `witty pack --channel testing --build 1`, the same choice in WittyStudio, and `module-build.yml`, which makes unsigned testing and nightly packages for every system. `witty check --server` takes `--line`.
- **What a route says about itself is kept:** `x-witty-timeout` and `x-witty-max-answer` end a route that takes too long or answers too much, `x-witty-csp: sandboxed-page` sandboxes a ticket page, and `x-witty-confirm` asks for the person's password, which the module never sees. `cx` says what kind of profile asks, whether it is away from home, whether it gave its password and which sign-in it is.
- **A catalogue entry says what a version adds:** its pages and menu entries, views, settings, data, shared features and the libraries it scans. Adding an older version no longer puts old words back on a module.
- **The tool:** `witty check` and `pack` take several module folders, `pack --out` says where packages go and `--all` leaves out a system a helper has no program for, `sign` takes `.witty/release.key` of your home folder, and `witty workflows` also writes Dependabot's settings and a README section, brings a view's `witty.js` up to date and takes `--tool`.
- **Manifest:** a setup step may say what it saves and show before another, a settings page may be for administrators or open a page of the module, a manifest is at most 256 KB, and a description at most 8000 characters. A module whose screens have data sources and no process is refused.
- [docs/SPEC.md](docs/SPEC.md) is the specification of module API 7.
- **The reader kit is about the book only**, for every format a module opens: `comic`, `epub` or `pdf` by what the book is made of, `failure` when it can't be read, the book's `language`, and a place that is saved a moment after the last turn. `witty.reader.annotations`, `settings` and `define` are gone from the bridge: they are the module's routes.
- **Seven additions module ports asked for:**
  - `programs` names the module's own programs: one of its processes, a cargo binary or `build` entry, or a file under `bundled/<os>-<arch>/`. witty builds and packs them, and `listTools` says where each is.
  - A cache folder (`witty::cache()`, `WITTY_CACHE`), never in a backup.
  - `ItemFile.modified`, and `path` in what `scanDescribe` is given.
  - `library.items.changed`: added, changed and removed items gathered into one event every 5 seconds, and `kinds` on a subscription, so a module isn't started for items of other kinds (WM1076).
  - `x-witty-enum-labels`: what people read for each value of a setting (WM1077).
  - `tool` in a screen's condition: whether the server can start a program.
- **`witty test` sets a route up first:** `x-witty-test-setup: <operationId>` on a route that has nothing to give yet. The route has to answer a 4xx its document lists, then the setup is called with its example, then the route has to answer well (WM1075 for a setup that can't be). A body of bytes is tried when its content has an `example`: text, or a `data:` address with base64.
- **Limits for each program a module starts:** `programLimits` beside `programs` says what one run may use. The host measures and holds each run by itself, outside the limits of the process that started it, and over its memory ends that run alone (WM5012). `Policy::of` takes the manifest and the process's name; `Process::programs()` gives what each uses. WM1074 for a name `programs` doesn't list.
- `witty` re-exports `Action` and `Node` beside `Answer`, and the whole SDUI crate as `witty::screens`, so a module needs no direct witty-screens dependency.
- The view bridge's `save` takes the documented `operationId` form (with `path` and `query`) for a file one of the module's routes makes; it refused it before. Its words about `storage` now say what hosts do: per person and module, 64 KB a value, 1 MB in all.
- The view bridge has `images`: the picture addresses of up to 200 items in one call, each with its own error, for photo grids.
- The view bridge hands back keys a view doesn't use (`key`: Escape, Back and the media keys), `control` has `skip` (seconds from where it is), and a view's paths must be relative, since the app opens it at a signed address (WM7001 for one starting with `/`).
- **Library files, the internet, a job's delay and an entry's rating** (module API 7):
  - `putLibraryFile` and `deleteLibraryFile` (`PUT`/`DELETE /v1/libraries/{id}/files/{path}`, capability `library.files.write`): a module streams a file into a held library made with `folder: true`, or one an administrator picked in a setting of `format: library`. Never replaces, 8 names at most, no links, `libraryFiles.maxBytes` in the manifest (4 GiB, at most 64 GiB), 201 with the item or 202 when the scan is slow. Rust: `witty::files`. New codes WM1050, WM1051, WM4043 to WM4048.
  - `network.internet`: a way out to the public internet only; private, loopback, link-local, CGNAT, unique-local, multicast and unspecified addresses are refused after DNS and at each redirect.
  - A job's `after` (up to `24h`): the first run waits that long after the module starts. WittyHost's test host runs such jobs by its clock, so `advance` moves them.
  - `LibraryEntry.rating` (`{system, value}`): the age limit holds a held library's items.
  - witty-gen: an operation may stream its request body (`x-witty-body: stream`) and may answer with a chosen 2xx status (`x-witty-chosen-status`).
- **Four additions to the Host API and Module API 7:**
  - **`writeBeside`** (`PUT/GET/DELETE /v1/items/{id}/beside/{name}`, capability `files.writeBeside`, medium risk): a module writes, reads and deletes small files (at most 8 MiB) beside an item, only under the names its permission's `beside` lists (`*.ext` or an exact name, at most 16). It overwrites or deletes only files it wrote, else 409 WM4035. New codes WM2010, WM4034 and WM4035; `witty check` says WM1043 and WM1044. `witty-host` writes into `h.item_folder(id)`.
  - **`getEncoders`** (`GET /v1/system/encoders`, capability `transcode`): the encoders the host's FFmpeg can really open, each with `name`, `codec`, `api` (`nvenc`, `qsv`, `vaapi`, `videotoolbox`, `amf`, `v4l2m2m` or `software`) and `hardware`. `Options::encoders` sets them in `witty-host`.
  - **`extends.doctor`** and the Module API's `GET /v1/doctor`: at most 32 checks (`pass`, `warn`, `fail`, with `detail` and `fix`). `Module::doctor`, `ModuleClient::doctor()` and `WittyHost::doctor()`, which waits 5 seconds and shows a module that can't answer as one failed check.
  - **`media.read.direct`** (high risk, opt-in) and `getItemLocation` (`GET /v1/items/{id}/location`): the absolute path of an item's file or folder, for a helper process that opens it with a native library. The sandbox gives that process read-only access to the library folders ([SANDBOX.md](docs/SANDBOX.md)).
- A call that comes between a process ending and the host noticing waits for the next one instead of reaching the ended one, and `witty test`'s recovery check waits up to 30 s for the restart.
- On Windows a module's CPU and memory are those of its job's processes, so a process whose parent number was reused by the module is no longer counted as its child; outside a job, a child counts only when it started after its parent.
- `module-ci.yml` checks a module's views in headless Chrome when its package.json has a `browser` script (`CHROME`, muted `CHROME_FLAGS`, `CI`).
- `module-ci.yml` installs a webview's Linux libraries when the module's Cargo.lock has one, and takes a `linux-packages` input for others.
- `witty check` refuses a module workflow that sets up Go or runs the API 6 `wittymodule` tool (WM1071).
- `witty new` and `witty workflows` add `.github/workflows/withdraw.yml`, which calls `module-withdraw.yml`: withdraw or restore a version from the Actions tab, signed in the `release` environment and committed.
- **Uploads** for a page action (WittyTV): `readUpload` (`GET /v1/uploads/{id}`, no capability) streams the file with `Range` and `witty-upload-name`, only to the module whose command got the id, until 10 minutes after the command answered and at most an hour after the upload (else 404 WM4001). Rust: `client.upload(id)`, `client.upload_part(id, from, to)` and `cx.upload(&req)` give a `witty::Upload`. `witty-host`: `upload`, `upload_command`, and `Options::durations`.
- **Streams with no cap:** a route's request body of bytes may say `x-witty-body: stream` in place of `x-witty-max-body`, and the module reads it with `witty::web::BodyStream`; route answers go through every host as they come, with their range, and no size cap (JSON the host reads stays capped). The view bridge's `witty.save` takes `operationId` (a GET route of the module's) in place of `data`, which the host streams to disk with no cap, resuming with `Range`. `witty-host`: `save`.
- **`WITTY_MODULE`:** every process gets its module's id; `cx.module_id()`, `witty::module_id()` and `witty::routes_base()` (`/api/v2/modules/<id>`).
- **`TranscodeRequest.copyVideo`** (default false) asks to copy the video stream and make only the audio and container anew, when the client plays the source's codec; the host falls back to a full transcode when it can't. witty-host keeps it on the session (`session_copies_video`).
- **`TranscodeRequest.length`** stops a stream of an item, input or disc media that many seconds after its start; the playlist ends there. witty-host honours it.
- **Disc titles by id:** `DiscTitle.index` is now `id`, the module's stable title id (DVD title number, Blu-ray playlist number; 0 = main), never a position; `TranscodeRequest.title` and `PlayoutEntry.title` name a title by it, and `ItemDisc` comes from the `disc.playback` provider's titles.
- **`extends.diagnose`** (capability `diagnose`): kinds of folder or file an administrator picks, `POST /v1/diagnose` of the module API, reported through the task API and ended with a `DiagnoseReport`; cancelled with `task.cancelled` (the module patches `cancelled` within 10 seconds), and failed by the host with WM4060 after 60 seconds without a patch (a later patch is 409). `patchTask` takes `cancelled` and `report`. Rust: `Module::diagnose`, `cx.task_progress`; `witty-host`: `diagnose`, `start_diagnose`, `wait_task`; `witty check`: WM1072, WM1073; `witty test`: `diagnose.report`, `diagnose.cancel`.

- **People (Module API 7).** A person's `id` is a string of 1 to 128 characters everywhere (`Person.id`, `person` and `watchedBy` of the Host API, `User.id`, `user.deleted`, `playback.*`, the statistics' `userId`): the server's profile ids are strings, as `hello.person.id` of a view already was. `Person` gains `maxAge` (the profile's age ceiling, left out when it has none) and `kindsOff` (`game`, `video`, `music`, `read`; always there, may be empty). `witty-host`'s made-up people are `"1"` (Alex), `"2"` (Sam, `maxAge` 12) and `"3"` (Robin, `maxAge` 15, games off); `Options::people` gives a host others. WittyStudio, the TypeScript bridge and the service template use strings too.
- **`witty test` has three people:** `admin`, `adult` and `kid` (`maxAge` 12, games and music off, the module's parental features off), each with settings and storage of their own. A feature example may say `"as": "admin"|"adult"|"kid"` (in `feature.json`) and runs as that person; with no `as` it runs with no person, as before. An example with `as` that is answered is also run with no person, and the module has to refuse it with 401 or 403 (`features.answer`).
- **Settings say what was set.** `getSettings` answers `set` (the keys an administrator really set, not defaulted) and `personSet` (the person's own keys, when the call has a person); `Settings::is_set(key)` asks. `witty-host` tracks them.
- **Reactions** (capabilities `reactions.read` and `reactions.write`, medium): `Item.reaction` (-1, 0 or 1, only with `reactions.read` and a person on the call), `PUT /v1/items/{id}/reaction` (`putItemReaction`, for the call's person), `listItems?reaction=1|-1`, and the event `item.reaction.changed {item, person, value}` (subscribing needs `reactions.read`, WM2002). A call with no person is 400 with WM4050, a value other than -1, 0 or 1 is 400 with WM4051. `witty-host`: `h.react(item, person, value)`.
- **The first pieces of `witty app`** ([docs/APP.md](docs/APP.md)): `witty-host` folder libraries (`Options::folder_library`, `WittyHost::add_folder_library`, `rescan` and `remove_library`), scanned with the module's identify and describe hooks, watched and scanned again 2 s after a change, with their files streamed from the disk with `Range`; `Options::people` and `Options::owner_only`; the new crate `witty-viewhost` (the bridge, the views' files and their policy, ticketed addresses and storage, taken out of WittyStudio, which now uses it), with `witty_viewhost::router` for an app; `witty_manifest::check_with` with `CheckOptions { views: false, .. }`.
- A module's page command answers `witty::Answer` (the SDUI Answer, with `Answer::refresh()`, `errors(..)`, `message(..)`, `go(..)` and the rest) and not a raw map; `WittyHost::command` returns it typed, and refuses a body that isn't one.
- **Rust only.** The Go SDK of module API 6 is gone: the `wittymodule` package and tool, `service/`, `host/`, the Go and TypeScript SDUI (`sdui/`, `kit/sdui`), `kit/facade`, `kit/web`, `kit/module-kit.sh` and its templates, `template/wittyhello`, `module.json`, `go.mod`, the Go CI and release workflows, and the old SDUI docs. `kit/view` (the host kit's scripts) stays. The README describes the Rust SDK.
- A process's `limits.reason` says why it needs its memory while it works; `witty test` then leaves it out of the module's low-end total (its own limit and the idle check still hold it).
- **Features first.** Idle is the one resource check that fails: `witty test`'s `budget.idle`. Busy use (`budget.start`, `budget.memory`, the module's declared total) is a warning, never a failure, and size is only reported: `check-lean.sh` fails only on layering, and the browser's frame says its weight. Builds favour speed: the `wasm` profile and the module template no longer optimise for size. Settings and manifest `pattern`s use the full `regex` engine, so Unicode classes work.
- `getServer` says `logoConsent`: whether the owner agreed to download logos, which the server enforces; a module keeps no consent of its own. `Options::logo_consent` sets it in witty-host.
- The view host follows the server's: `witty.storage` is per person and module (shared by its views, synchronised, 64 KiB a value, 1 MiB in all); media and image addresses last up to an hour, a socket address 60 seconds and one connection; `hello.person.id` is a string; module routes can't start with `views/` or `storage/` (WM1032).
- **Scan visibility** (capability `scans.read`, medium): the events `library.scan.started` and `library.scan.progress` (at most 1 a second for each scan), `scan` on `library.scan.finished`, `getLibraryScan` (`GET /v1/libraries/{id}/scan`, `library.read`) and `cancelLibraryScan` (`DELETE`, for a library the module holds, WM4009). `witty check` refuses the events without the capability. `witty-host`: `scan_started`, `scan_progress`, `scan_finished`.
- **Scan grouping:** `extends.scan.batch` makes the host send each folder to `scanIdentifyBatch` (1 to 512 files, one result each in order, else WM3002) in place of `scanIdentify` (`Module::scan_identify_batch`; WM1034); `extends.scan.hashes` sends `Identify.hashes` (`crc32`, `md5`, `sha1`; WM1035); `Identified.artwork` names sibling pictures the host takes in as the item's; `Library.readNfo`.
- **`Library` says more:** `paths` (the folders, at most 64, only to a module with `library.write`), `createdAt`, `lastScanAt` (left out until a scan ended), `itemCount` and `scanning`, in `listLibraries`; `witty-host` fills them from its test libraries.
- **Tasks** (capability `tasks`, low): `createTask` and `patchTask` show a task on the Tasks page (at most 16 open, then 429 with WM4033; open tasks fail when the module stops), and the event `task.cancelled` tells the module an administrator cancelled it. `witty-host`: `tasks`, `cancel_task`, `client_as_module`.
- `witty pack` refuses a package a host wouldn't install: more than 20,000 files or 4 GB opened up (WM6022), with the host's own limits and words.
- **Bundled native code** ([docs](docs/EXTENSION-POINTS.md#bundled-native-code)): users install nothing. `bundled` in `witty.json` credits each native part (name, version, SPDX licence, https source, licence text, optional source offer, and its files per platform under `bundled/<os>-<arch>/`). A process with `helper: true` is the only one that loads native code: `witty pack` builds it with glibc on Linux and puts it under `bundled/<os>-<arch>/`; the host starts it from there with `WITTY_BUNDLED` (on Linux also the whole of `LD_LIBRARY_PATH`), and the module reaches it over its process sockets. Rust: `witty::bundled::path` and `witty::bundled::user_library`.
- **Bundled trees:** an entry of `bundled[].files.<platform>` that ends in `/` lists a whole folder tree (a Java runtime, say); a helper's `entry` may be a path inside it (`jre/bin/java`) and takes `args` (at most 64; the host expands `$WITTY_BUNDLED` and `$WITTY_DATA`), run directly with no `programs` capability; `witty pack` gives `0755` only to programs under `bundled/` (ELF, Mach-O, PE, `#!`) and `0644` to the rest; a package holds at most 20,000 files and 4 GiB unpacked; WM1040 covers a bad entry path or args.
- **`native.userLibrary`** (high, opt-in): one library file an administrator supplies in the setting that says `x-witty-user-library`, given to helpers as `WITTY_USER_LIBRARY` when it is an absolute path to a file that is there. `witty-host` gets `Options::user_library` and `Options::bundled_dir`.
- **Credits in every package:** `witty pack` writes `credits.json` and `CREDITS.md` from the `bundled` entries and the crates each program links (`cargo metadata`, for its target), and only a platform's own `bundled/` goes into its package. The new crate **`witty-credits`** does it, for apps too, and reads `credits.json` back (`CreditsFile::parse`).
- **New checks:** WM1036 (a native file nothing lists), WM1037 (a bundled part without its credit), WM1038 (a GPL part without its source), WM1039 (a linked crate without a licence text), WM1040 (a helper without its program, or a user library setting that can't work) and WM1041 (a file whose path names dvdcss, aacs or bdplus is never packed; no waiver).
- **Windows programs carry their C runtime:** `witty pack` builds every `*-pc-windows-msvc` program with `-C target-feature=+crt-static` (kept with the caller's `RUSTFLAGS`), and WM1042 refuses a `.exe` or `.dll` in the package that imports `vcruntime*.dll`, `msvcp*.dll`, `ucrtbase.dll` or `api-ms-win-crt-*.dll`, read from its PE import table.
- **Removed:** the `libraries` capability, `findLibrary` (`GET /v1/system-libraries/{name}`), `Grant.libraries`, WM4024 and `witty-host`'s `Options::library`. A module never reaches the system's libraries.
- **View bridge `witty.copy({ text })` and `witty.open({ url })`:** copy to the clipboard (at most 1 MiB; `{ copied }`, with the app's own "Press Ctrl+C to copy" when it can't) and open an `http:`, `https:` or `mailto:` link outside the app (at most 2 KiB; `{ opened }`). Views never use `navigator.clipboard`.
- **The reader bridge is file, progress, report and the book half:** `witty.reader.annotations.*`, `witty.reader.settings.*` and `witty.reader.define` are gone (with WM4017 and WM4018), and so is their store in `witty-host`. A reader module keeps annotations, bookmarks, settings and definitions itself, in routes the view calls with `witty.call`.
- **Readers that take books apart:** `extends.readers[].book: true` makes the module answer the book half of `witty.reader.*` (info, page, chapter, search) with four `x-witty-auth: host` routes (WM1033 when one is missing or wrong), and `readItemFile` takes an optional `Range` (206, at most 4 MiB a call, 416 past the end). `witty-host` asks those routes through `reader_ask`, `reader_page` and `reader_chapter` (now async).
- witty-gen's client API server output is a thin router: one non-generic `rt::router(Vec<rt::Route>)` and an `rt::on(op, &host, closure)` per operation, whose one boxed future reads the body, calls the trait and writes the answer. The server's `rt` gives `Route`, `on`, `router` and `Answering`; `S` no longer needs `Clone`.
- A claim's `Identified.files` names are matched as readScanFile's siblings are (exact, then the one ASCII-case match); the item lists the real names.
- **WittyScreens, the SDK for screens** ([docs/screens](docs/screens/README.md)), in Rust. It replaces `sdui/` and `kit/sdui`.
  - **SDUI 9.** One version number for the schemas, the catalogue and every document. Unknown fields are refused.
  - **One layout engine.** `Stage` places everything on a page, so every app that uses it draws the same thing.
  - **`witty screens`** checks, lints, edits, draws, tests and documents screens. `witty check` checks a module's screens too.
  - **An editor** with a live phone, tablet, television and desktop, also in WittyStudio.
  - **A `screens` template** for a module with no program.
  - A module's command names an operation with `call`, in place of a method and a path.
  - A module's `theme` can be left out, and has no `scope`: it is always the module's ID.
- **`readScanFile`** (capability `media.read`): a module that identifies scanned files reads their bytes with `Range`, at most 1 MiB a call, and only a file the host sent to its `scanIdentify` in the last 10 minutes (anything else is 404 with WM4001). `witty-host` gets `scan_identify` and `advance` to test it.
- **Module API `uiCommand`** (`POST /v1/ui/commands/{command}`, since 7.0): the host forwards an app's page command to the module that owns it and gets an SDUI Answer back (`errors` keeps a form open). Rust: `Module::command` and `WittyHost::command`. An unknown command is 404 WM4001.
- **`readScanFile` also reads siblings:** a plain file directly in the same folder as a path sent to `scanIdentify` (the data file a disc sheet names), by its name, within that sent file's 10 minutes; no subfolder, no `..`. `witty-host` gets `scan_folder_file` to put one there.
- **Host API for recordings:**
  - `putWake` and `deleteWake` (capability `jobs`, at most 64): the host starts the module at a time and sends the event `wake.due`. A wake that came due while the host was off fires at its start.
  - `putActivity` and `deleteActivity` (capability `jobs`, at most 16): what the module is doing, on the host's Tasks page, until its process stops.
  - `getActivity` and the event `activity.changed` (no capability): how many play sessions are active, and a message only when that goes between none and some, so a long background check can rest while people watch.
  - `getFolderSpace`: the free and total bytes of the volume a folder setting is on (`files.read` or `files.write`).
  - `transcode`: `output.append` goes on at the end of a recording, and `title` chooses a disc's title, in the request and in a playout entry.
  - New codes WM4022 and WM4023. A call may name several capabilities with `|`, and any of them is enough.
- **Host API for live TV:**
  - `changeTranscode` (`PATCH /v1/transcode/{session}`, capability `transcode`): `maxHeight` (144 to 4320) and `maxKbps` (100 to 200000) of a running HLS session, applied at the next segment boundary on the same timeline and playlist. WittyHost keeps them per session (`session_limits`).
  - `ratingsAllowed` (`POST /v1/ratings/allowed`, capability `users.read`): whether a person's limits allow ratings of `us-tv`, `mpaa` and `age`, as `itemsAllowed` does for items.
  - `getServer` (`GET /v1/server`): the server's address, name and version, with no capability.
  - A playout entry's `slate` is an object: `text`, `image` and `next` (title, image and time). It was a path.
  - A playout entry's audio starts at its video's start.
  - Feature events: a provider emits its contract's event `type`, and the host delivers it as `<feature>.<type>`. `events.subscribe` names may have hyphens, and `witty check` refuses a subscription to a feature the module doesn't use or provide (WM1026).
- **Host-only routes and feature sources:** `x-witty-auth: "host"` marks a route only the host calls (never mounted for apps, 404 to a person or ticket; not a socket; `witty test` skips it). `transcode` takes `feature: {name, route}`: the host reads a route of the module that provides the shared feature (named in `uses`) as an MPEG-TS input. WittyHost has `Options::provide_route` and `session_feature_read`.
- **Fixed:** an update that moved something to another part of the page could lose it.

## 0.6.1-alpha

- **Module API 7: extension points and shared features**, for WittyMediaServer 0.9.5-alpha and newer ([docs/EXTENSION-POINTS.md](docs/EXTENSION-POINTS.md)). `API` and `MinAPI` are 7, and `FirstServer` is `0.9.5-alpha`: `check` refuses an API 6 manifest and a `minServer` before 0.9.5-alpha. Specification 7.0.
- `integration.json` is format version 2. It adds:
  - `extends`: menus other than the main one, item and library actions, player controls and background jobs;
  - `provides` and `uses`: shared features, with a name, a version and a range.
- A module names a range in `host` for every host feature it uses: `http`, `web`, `host`, and the new `ext` and `features`. It needs nothing else from a server.
- **The service:** `service.Config.Jobs` answers `job.run`, and `service.Config.Features` answers `feature.call`.
- **The host API (version 3):** `host.Client.Feature` and `CallFeature`, with `host.ErrNoFeature`.
- **The template module**, `template/wittyhello`, uses every extension point. Its tests show that a module built only from the public packages passes every check a server makes and answers every call a server makes.
- The catalogue's integration summary carries `extends`: what a version adds, and which features it offers and uses.

## 0.6.0

- **Module API 6, for WittyMediaServer 0.9.** `API` and `MinAPI` are 6 and `FirstServer` is `0.9.0-alpha`: `check` refuses an API 5 manifest, a `minServer` before 0.9.0-alpha, and a `maxServer` that stops before it (it says `0.9.x`). From API 6 a manifest and a catalogue version must say their `status`, and `maxServer` is one series, never `0.x`. Modules for 0.8 servers keep their 0.8 line, built with WittyModule 0.5.6. Specification 6.0.
- **The host API is always there:** `host.ErrNoHost` is gone; `host.New` still answers an error for a service started outside a server.
- **Web kit:** the tokens have `--bar-space` (the room the app's bar takes) and `--sub-bar` (a page's own bar) in place of `--topbar-h`.
- `sdui/core` follows the server's 0.9 `pkg/sdui`, with the server's `i18n` markers copied beside it (`sdui/core/i18n`); `kit/sync-sdui-core.sh` copies both.

## 0.5.6

- **Safer store text:** names, descriptions and other store and manifest text refuse hidden control and direction characters, and a module's name is checked like the rest.

## Developer notes for 0.5.6

- Fuzz tests for the catalogue, manifests, withdrawals and integration files.
- The unused `keysOf` is gone from `integration.go` (staticcheck U1000).

## 0.5.5

- SDUI core synced from the server (a focusable list's rows stay focus stops; a List's rows carry their items' buttons). Text files are checked out with LF, and module-kit gives every module a .gitattributes that says so (#7).

## 0.5.4

- **Module API 5 only.** `MinAPI` is 5: `check` refuses a manifest of API 3 or 4, and `Supports` says to install a version built for module API 5. `SDUIFromAPI` and `IntegrationFromAPI` are gone: every helper, program and web module carries `sdui.json` and `integration.json`. This module's own manifest says API 5. Specification 5.0.
- `sdui/core` and the SDUI kit follow the server: `meta.refreshSec` (a page with something in progress asks to be drawn again while open), the `manage-libraries` and `manage-library` pages with focusable lists, and the layer rules.
- `service.Item` has `versionOf` and `versionLabel`: the item it is another version of, and what this version is called, as the host's `Item` answers them.

## 0.5.3

- **Scan hooks.** `integration.json` gains `scan` (`ScanPart`): the kinds of library a module scans (`libraryKinds`), whether it answers `identify` and `describe`, and the facet such a library can be held to (`console`). The server walks the library's files and calls the module's service: `scan.choices` (`ScanChoices`), `scan.identify` in batches with a last `Done` call that answers every item (`ScanItem`: files in order, kind, title, tagline, year, facets, which item it's another version of), and `scan.describe` (`ItemFields`). `service.Config.Scan` (`ScanHooks`) answers them; `check` checks the part. The catalogue summary lists the kinds a module scans.
- Host API: `SetItem` (`PATCH /items/{id}`) sets an item's generic fields from what a module found out later (never a field a person typed), and `Rescan` (`POST /libraries/{id}/scan`).
- `sdui/core` and the SDUI kit follow the server: a Notice can carry a quieter second button (`dismissLabel`, `dismissOp`, `dismissParams`, sent as `dismiss`); the command `setup.skip` puts off a module's setup step; the disc commands (`disc.*`) are gone from the catalogue, now WittyDVD's and WittyBluray's own (`wittydvd.*`, `wittybluray.*`).
- `kit/web`: the app's parts a bundle may use follow the server after WittyCouch, WittyRigs, WittyPlay, WittyDisc, WittyCD, WittyTuner, WittyPhotos and the readers took their screens.

## 0.5.2

- **A module's SDUI can declare its own commands.** `sdui.Module.Commands` (`sdui.Command`, `sdui.CommandParam`, the server's `CommandSpec`) lists the actions a module's screens use: each is `<module>.<name>`, calls one of the module's own routes (`/api/modules/<module>/…`) with its method, body and parameters, and is checked as the server checks it. A server merges them into its live catalogue, so the apps run them without knowing the module.
- `sdui/core` follows the server: a dock entry can be `current` (`DockEntry.Current`), so a page under a dock destination (a store under Settings) lights it.

## 0.5.1

- **A module's SDUI sources know who is asking, and its cards can carry everything the server's do.** `sdui.Viewer.User` is the account a page is for, so a source can answer with that person's own things (what they played, their friends, their saves). `sdui.Item` is now the server's own card (`sdui/core`'s `Item`), so a module's items carry a row's switch or choice (`Control`), what tapping does (`Action`), the text at its end (`Trailing`), a detail panel's buttons (`Actions`), a game's other names (`Titles`) and the rest; `Action`, `Control`, `ItemAction`, `Titles` and `Programme` are the server's types too. Needs a server that sends `viewer.user` (WittyMediaServer 0.9.0-alpha).

## 0.5.0

Module API 5, for WittyMediaServer 0.9.0-alpha: a module owns its whole feature (its routes, data, screens and settings). A server of module API 5 takes API 5 modules only.

- **Module API 5** (`API = 5`): a module owns its whole feature and says what it adds to a server in `integration.json` beside `module.json` and `sdui.json` (`Integration`, `ParseIntegration`, `Check`, `Summary`): its HTTP routes (who may call each, the item it names, WebSockets, streams, limits,), what its web bundle adds to the web app (routes and full-screen frames, libraries of a kind it draws, card art and links, players, readers, Settings sections, setup steps, menu folding), its SDUI commands, its own database, its lifecycle calls (`lifecycle.install`, `.upgrade`, `.enable`, `.disable`, `.uninstall`) and the live sessions it reports. Required from API 5 for anything a server runs; `wittymodule check` checks it, `pack` ships it, and `catalog-add` refuses a release without one (or with one a server would refuse) and lists its summary as `integration`.
- `service.Config` gains `HTTP` (the module's routes, reached at `/http<path>` once the server has checked who may call them; `service.Who`, `People`, `Admins` read who is asking) and `Lifecycle`. A server of API 5 tells a service where its host API is as it starts it (`StartParams`, `service.Host`).
- `kit/web`: the one builder for every module's web part (`build-bundle.mjs`, shared by all modules instead of a copy in each; Vite 8's `codeSplitting`, and the app's router shared as web host API 5 does), the types of what a bundle is given (`kit/web/host`, package `@wittywilla/wms-host`: `ModuleHost`, `Registration`, `CardParts`, …), and the app's design tokens (`kit/web/tokens.json`, from WittyMediaServer's `scripts/export-module-kit.mjs`) for a module's stylesheet to use as `var(--name)`.
- `kit/web/app-exports.json` and `@wms/app/<path>` imports: a screen moved out of WittyMediaServer's web app keeps using the app's own parts it used (its API client, state, UI kit, settings rows…), read from the app at run time. The builder takes the module's own Vite, finds `web/index.ts`, and gives an app part's default export as it is.
- `integration.json`: a web route's part may end in `*` (`/page/wittyplay-*`).
- The SDUI core (a copy of WittyMediaServer's `pkg/sdui`) is now public, `sdui/core` (it was `sdui/internal/core`), so an app or player that draws SDUI (WittyMediaPlayer's engine) builds with WittyModule rather than with the server.
- New package `host`: a module's way back to its server (items and their files on a person's behalf, `May`, settings, secrets, pictures, live sessions, notifications, events, tasks).
- The SDUI kit follows the server at this release: its catalogue (WittyPlay's commands at the module's paths, `/api/modules/wittyplay/…`; the library admin, new library and match sources; library and metadata commands) and `sdui/core`.

## 0.4.0

Module API 4 and the SDUI kit at catalogue revision 8, for WittyMediaServer 0.6.0-alpha to 0.8.x. (0.3.0, published 2026-11-02, is module API 3: everything built for 0.8.0-alpha needs this version.)

- The SDUI kit's last sync for revision 8: `emptyHint` and `emptyAction` on Shelf, Grid and List (`EmptyAction`, checked as the server checks it), the `library.scan` and the other new commands, the `object` command parameter type, and the new sources. The core, `catalog.json` and the schema are the server's head.

- The SDUI kit follows the server's additions to revision 8: the `QR` component (`qr`, `QRProps`) and an item's `link`, a custom page's `slot` (checked), the `formats` source and the other new sources, a page-level `FilterBar` (`FilterBarProps`: `target` optional, `reading`, `format` and `minRating` fields) and the `wittyplay.room.leave` command.

- The SDUI kit follows WittyMediaServer's catalogue revision 8: `sdui/internal/core`, `catalog.json`, the schema and `sdui.CatalogRevision`, and the TypeScript kit: `Form` (and `form`), list rows with controls (`Control`: switch, select, field, slider), `ItemAction` with glyphs, an action's `as: 'layer'` and `confirm`, a page's `regions` (status bar items, the system dock; checked), settings pages' `slot` (`you.games`, `people.profile`; checked), command params of type `bool` and `ints`, `CommandSpec.module`, the `person` card's presence badges, `focusGrow`, `detail` and `focusable`, and the visualizer's `speedPct` and `colour` (`effect` or `theme`) controls in the catalogue's music table.

- The SDUI kit follows WittyMediaServer's catalogue revision 6 (it was two revisions behind): `sdui/internal/core` (now with the data tables and experiences the library embeds; `kit/sync-sdui-core.sh` copies them), the copies of the catalogue and schema, `sdui.CatalogRevision`, and the TypeScript kit's lists (the `Carousel`, `CrossBar`, `WidgetGrid`, `Widget`, `NumberedRow` and `Credits` components, the `serverStatus`, `credits` and `filmography` sources, the `plate`, `block` and `logo` card styles, the headset and Quest form factors, `personParts`). New in it for modules: a source may yield `person` items, drawn by the `person` card style (a photo or initials, a name, a line, badges; it opens something only when the item has a route), and the commands `wittyplay.room.create`, `.room.join`, `.room.invite`, `.state.save`, `.state.load`, `.state.delete` and `.controller.assign` (with `rewind.open` and `controller.remap`, which the game player handles itself), whose catalogue entries list the `params` they take.
- The SDUI kit follows WittyMediaServer's catalogue revision 4: `sdui.CatalogRevision` and the TypeScript kit's lists (with `Dock` and `KeyLegend`), the copies of the catalogue and schema, and the server's validator in `sdui/internal/core`, with `watchLater.remove` and `inWatchLater`. A file the kit writes says `"catalog": 4`; files made for an earlier revision are still taken.
- The SDUI kit's copies of the server's catalogue and schema (`sdui/`, `kit/sdui/`) are WittyMediaServer 0.8.0-alpha's: the `books`, `statistics` and `liked` sources, rows for each series or author of a books library (`bookSeries`, `bookAuthors`), the layouts and theme tokens, and `topShelf` on a module's source, which offers it for Apple TV's Top Shelf (only a source with no required parameters and no `pageKinds`).
- **The module specification**, [docs/SPEC.md](docs/SPEC.md): Specification 4.0, module API 4. Everything a module is held to, in one place, with what API 3 differs in, the server's overrides, and a change log of its own.
- `wittymodule check` lists every problem, not just the first, one line each and located by file and field or JSON path: `module.json: maxServer: ...`, `sdui.json: /pages/0/title: ...`. The SDUI checker's warnings are printed too, and don't fail it. A module whose `status` is `experimental` or `incomplete` passes, with a warning naming its status and note.
- **A catalogue entry says how finished a version is, and what it adds to the apps:** `status`, `statusNote` and `ui` on a version (`ui`: its pages by id and title, its menu entries by label, whether it has settings, and how many sources and inserts it has; at most 32 pages with titles of 120 characters and 16 labels of 40). `wittymodule catalog-add` takes the status from the release's manifest and sums up the `sdui.json` inside its signed archive (`sdui.Summary`), checked against the signed list; it refuses an API-4 release with no `sdui.json` or one a server would refuse. Readers that don't know the fields ignore them, so the format stays 1.
- **A version says how finished it is:** `status` in `module.json` (`stable` when left out, `beta`, `experimental` or `incomplete`) and `statusNote`, one line of at most 500 characters saying what isn't done or may break, required for `experimental` and `incomplete`. A server warns before installing an unfinished version and asks an administrator to agree. `Manifest.Problems` lists everything wrong with a manifest, each with its field; `Validate` still reports the first.
- `sdui.Check` (and so `wittymodule check` and the golden test) is the server's own validator: `sdui/internal/core` is a copy of WittyMediaServer's `pkg/sdui`, kept current with `kit/sync-sdui-core.sh` and compared with a server checkout beside this one by the tests. A module that passes is no longer refused at install for its SDUI (a settings label over 80 characters once passed). `wittymodule check` also refuses data sources on a module that isn't a helper.
- **A service module answers the server's SDUI calls:** `service.Config.UI` (`sdui.Answers`) answers `sdui.items`, `sdui.image` and `settings.changed` on the helper protocol, which a service otherwise refused as unknown methods.

- Module API 4: a module carries its own SDUI, `sdui.json` beside its manifest: its pages, sections, components, data sources, views, menu entries, settings and theme scope (WittyMediaServer docs/SDUI-MODULES.md). `wittymodule check` requires it from API 4 and checks it; `pack` puts it in every archive. The kit is `sdui/` for Go (write, check, golden test, answer the server's `sdui.items`, `sdui.image` and `settings.changed`) and `kit/sdui/` for web bundles. Servers that take API 4 still take API 3.
- The kit writes the licence each project's own `module.json` or `package.json` names, instead of Apache-2.0 for all of them. Running it again no longer undoes WittyCouch Host's README.
- `pack -prebuilt <folder>` packs a program built with something other than Go, for the systems it was built for. The kit leaves such a repository's release workflow alone.
- A catalogue entry can list screenshots. `catalog-sign` also writes `catalog.json.key`, the public key a store offers the first time an admin adds it.
- A service and the server send every field across, by its Go name, including those hidden from JSON. Only what is live stays behind.
- `pack` writes THIRD-PARTY-NOTICES.txt into each archive: the license of every library in a module's programs. A library with no license file stops it.
- The kit: a helper with a part in the browser builds that first and packs them together, and modules without a lock file install their packages unlocked.

- `DiagJob` and the `diag.*` notifications: a module can check what it reads, and report as it goes.
- Module API 3 is also the oldest a server now takes, and a module's `minServer` starts at 0.6.0-alpha: nothing of a module is compiled into the server from there on.
- A helper can ask for the `programs`, `devices` and `data` permissions, bring more programs with it (`programs`), and have a part in the browser (`webEntry`, `webStyle`, built with `pack -web`).
- Module API 3. A helper can tell the server things unasked with `Notify`, and report background work with `ReportTask`. A web module can add pages to the app, listed in its manifest.
- The catalogue: `Catalog` and its checks, and `wittymodule catalog-add`, `catalog-check` and `catalog-sign`. One signed file saying which modules exist and where each version's files are.
- WittyModule is now a project of its own, developed and released from this repository.
