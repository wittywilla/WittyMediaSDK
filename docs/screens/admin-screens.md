# What SDUI 9 adds so settings, health, backup, logs and connect are screens

The web app on the Rust server is a thin SDUI 9 renderer, like the client, and its old hand-built
pages go. What those pages did is said here once, so every app draws it the same way and every
module can use it. The gap list it answers is in the coordinator's notes
(`sdui9-gaps-from-web.md`, 2026-12-18).

The rule throughout: **the server decides, the app draws.** An app never works out what a page
means. It draws controls, sends what a person enters, and draws the server's answer. The few
exceptions, where the app must act without a round trip, are named below: conditions between
controls, filtering a list as someone types, a countdown, and a live log.

## Controls

A `Control` stays the one thing a row carries (`ListItem.control`). It gains kinds and fields; a Form
still saves every named control in one command.

| `type` | What it is | Its `value` |
|---|---|---|
| `switch` | on or off | bool |
| `select` | one of `options`, in a menu | string |
| `check` | a tick box at the row's start; rows whose checks share a `name` are one choice of many | bool (the Form sends the chosen `option`s as a list) |
| `radio` | a round button at the row's start; rows whose radios share a `name` are one choice of one | bool (the Form sends the chosen `option`) |
| `field` | typed text; `input` says what kind | string or number |
| `secret` | a password, or a pin (`input: "pin"`): always masked | never sent to an app; `hasValue` says one is stored |
| `slider` | a number between `min` and `max` | number |
| `path` | a folder or file on the server: a field with **Browse** | string, or string list when `multiple` |
| `colour` | `#rrggbb`, with a swatch; `allowEmpty` keeps "none" | string |
| `list` | rows of the same few fields, each removable, and **Add** | list of objects, by the `item` controls' names |

- **`field.input`**: `text`, `number`, `url`, `search`, `email`, `time` (`HH:MM`), `date`
  (`YYYY-MM-DD`). A time or a date is in the server's time zone, the one its schedules run in,
  whatever the viewer's is. `autocomplete` passes the platform hint (`current-password`,
  `new-password`, `one-time-code`).
- **A secret is a type, not a flag.** A password or a pin is `type: "secret"` (`input` is
  `password`, the default, or `pin`), never a `field`, so an app that doesn't know it draws nothing
  rather than plain text. A `field` with `input: "password"` or `"pin"` is dropped before an app
  sees it.
- **A stored secret** (`hasValue: true`, with no `value`) shows as set ("••••••••", read as "Set").
  It sends nothing unless someone types a new one, so a secret never comes back from the server.
- **Masking, in every app.** A secret is drawn as eight dots whatever its length, and its
  accessibility entry has `secret: true` and `input`. While it is typed, an app:
  - draws a dot a character, and says it as "password, 6 characters", never the characters;
  - shows a number pad for a `pin` (and for a `number` field);
  - turns off spelling checks, autocorrect, predictive text and the keyboard's history
    (`autocomplete` passes only the hint the control gives), and lets nothing be copied or cut
    out of it;
  - offers Show and Hide in its text box only when the control says `reveal: true`.
- **A secret never comes back.** A server and a module never put a secret's value in a page: the
  SDK takes any `value` off a secret and sends `hasValue` (set or not set) instead. A Form sends a
  secret only when someone typed one; left empty, it means keep the one stored. The golden case
  `forms-secret-phone` holds every renderer to this.
- **`unit`** follows a field's or slider's number: "kbps", "minutes".
- **Checks**, made by the app as someone types and again by the server on save: `required`,
  `pattern` (a regular expression always matched against the whole text, with `patternHint` saying
  it in words; only what Rust's and JavaScript's expressions read alike: no lookaround and no
  backreferences, so a pattern that uses them is dropped before an app sees it), `min`/`max`
  for numbers, `minLength`/`maxLength`, and `matches` (another control's name: "the passwords
  match"). `error` is the message a control shows now. The server sets it when it answers
  (`errors`, below). The app sets it for a failed check, with the catalogue's words.
- **Choices with hints** are rows: each option is a row whose `check` or `radio` stands for its
  `option`, with the hint as the row's subtitle and `disabled` on the control. A row with a
  control is as high as its words need: labels, hints and what is chosen wrap and are never cut, and
  a control with no room beside its label stands under it.
- **`options`** of a select gain `hint` and `disabled`.
- **Conditions**: `showIf` and `enabledIf` are `{name, equals?, not?}`. `name` is another control in
  the same Form. Without `equals` the condition is that control's value being truthy. The app
  works this out as values change, with no round trip. `showIf` hides the whole row, and a hidden
  control's value isn't sent.
- **Save on change**: `save` is an action (a command) run as soon as the value changes, with
  `params.value`, `params.name` and `params.values` (`{name: value}`). With the command
  `settings.save` (`{module, page, scope}`), this keeps a module's setting: `scope: "profile"`
  for one the module declares person-scoped, so a view keeps a person's choice with no storage of its
  own. A row saved this way needs no Save button. If it fails, the
  control goes back to its old value and the answer's message shows.
- **`path`**: **Browse** opens the server's own picker screen as a layer (`pick` is `folder` or
  `file`, `root` is where it starts). Choosing in it answers `set` (below) to the control that opened
  it. Typing a path works too.
- **More than one line**: a `field` with `multiline` holds up to 262,144 characters (256 KiB of plain text), such
  as a pasted playlist; any other holds up to 2,000. `maxLength` is less, never more. A module's setting of
  the kind `string` takes `multiline` too.
- **`list`**: `item` is the list of controls each entry has; `min` and `max` bound how many there are.

## Actions

`Action.type` gains three kinds, and every action gains confirmation by password or phrase.

Values only one kind uses go in its `params`, so every action stays small.

- **`copy`**: puts `params.text` on the clipboard and says "Copied". Where the platform's clipboard can't
  be reached (a browser on a plain http address), the app shows the text selected and says
  "Press Ctrl+C" (Cmd+C on a Mac). Every app does the same.
- **`download`**: saves `url` as `params.filename`, signed in. `url` is a path on the same server
  (`/api/v2/...`), never a full address: `external` opens pages elsewhere. This saves a file.
- **`play`** is of exactly one thing: a title (`item`), a stream this server made (`url`, a path under
  `/api/v2/`), or something of a module's own (`params.key` and `params.module`). A stream's `params` have the
  names of the module API's `Playing`, and `witty_screens::Stream` is the type:

  ```json
  {"type": "play", "url": "/api/v2/modules/wittyradio/stations/7/live.m3u8?ticket=…",
   "params": {"kind": "music", "contentType": "application/vnd.apple.mpegurl",
     "title": "Station 7", "subtitle": "The song that is on", "picture": "/api/v2/modules/wittyradio/stations/7/logo?ticket=…",
     "live": true, "session": "…", "nowPlaying": "/api/v2/…", "ttl": 21600, "renew": "/api/v2/…", "cast": true}}
  ```

  - `at` is where it begins, in seconds; `duration` how long it is. With `keep` the app says how far it is, as it
    does for a title: of `item`, the title whose history it is, or without one of `session`.
  - `nowPlaying` answers `{title?, subtitle?, picture?}` and is asked every 15 seconds while it plays.
  - `ttl` is how long the addresses are good for. A minute before, or when one is refused, the app asks `renew`,
    which answers a whole `Stream`, and goes on where it was.
  - `cast` offers "Play on": the other device is given the same addresses, so their tickets must be enough.
  - `queue` is a list of such streams, each with its `url`, and `start` which plays first: the same one as the
    action's own (`Action::streams`). `next` and `previous` (`{item | key, title?}`) are for a module that decides
    as it goes.
  - A key (`Action::play_key("wittyradio", "station/7")`) is posted to the server, which asks the module's
    `playOpen` and answers a `play` action of a stream.
- **`upload`**: asks for a file (`params.accept`, a list of types or endings such as `["video/*"]` or `[".zip"]`; `params.maxMb`), sends its bytes as
  they are to `POST /api/v2/uploads?action=<screen>/<params.name>`, showing how far it has got, and gets back an
  upload ID. Then it runs the command `op` with its `params` and `params.upload` set to that ID.
  Commands stay JSON. `params.name` is the action's name on its screen: the server finds the action's own
  `maxMb` by it (413 when the file is larger), and the ID belongs to that action and the person
  who uploaded, used once, for an hour. An upload without a name is dropped.
- A **Button** says any of these itself: `download` (a path) with `filename`, `copy` (a text), or
  `upload: {name, accept, maxMb}` next to its `op`. A Button and a Form both take `confirm`, `reauth`
  and `phrase`.
- **`confirm`** stays the yes/no question. Next to it:
  - `reauth: password | passwordAndCode`: before running, the app asks for the person's password,
    and their sign-in code for `passwordAndCode`, and sends them as
    `params.confirm = {password, code}`. The server says which kind, because only it knows whether
    the account has a second factor (`RenderContext::second_factor`). A command that says
    `reauth: true` in its module's file asks on every button, and the server refuses it without the
    password (403 WM4062). The module never gets `params.confirm`.
  - `phrase`: the text someone must type before the button works ("type the server's name").

A server's own commands beyond the catalogue's (its admin screens', such as `admin.backup.check`)
are told to the page checker and the renderer with `ModuleSet::with_server_commands`: bare names,
taken like the catalogue's. The page checker itself (`validate_page` and the rest) comes with
witty-screens' default `tools` feature; a server that checks pages turns it on. What a server checks
on every PUT, a profile's own arrangement and density, is there without it.

## How a command is run

An app runs a command action by posting it: `POST /api/v2/commands/{op}` with `{screen, section?,
item?, params?}`, the screen it was pressed on (and its section). `params.confirm` and
`params.upload` carry a re-entered password and an upload's ID. The server checks the screen offers the command to this
person before it checks the person may run it. The server's own commands are bare (`watched.set`); a
module's are `<module>:<name>` (`wittyplay:room.create`), which the server passes on to the
module. An action never carries a method or a path, and no app maps a command to a route.

## What a command answers

A command answers an `Answer`, and the app does what it says, in this order:

- `errors: {name: message}`: each named control shows its message, and nothing else happens.
- `set: {name: value}`: sets controls of the page under it. This is how a picker gives its choice back.
- `replace: [Node]`: swaps the page's nodes that have the same IDs. This draws a test's result inline,
  and turns a wizard's step into the next one.
- `refresh: true`, or a list of section IDs: asks the server for the page, or those sections, again.
  A section is asked for by the server's section route with no cursor.
- `go`: an action to run next, such as a follow-up form as a layer (pairing, approving a device, a
  backup's next step).
- `close: true`: closes the layer it came from.
- `message` and `tone`: a short note ("Saved", "Could not save"), shown for a moment.

A command always answers 200 with an `Answer`, and the app does only what it says: `{refresh: true}`
is the answer with nothing more to say, and asks for the page again. A command the server doesn't
carry out yet answers 501.

A command that fails answers a Problem (`application/problem+json`: `title`, `detail`, `code`,
`fix`), and nothing on the page changes. The app shows it where the command came from: in a form or
a layer, as a banner at its top in the "danger" tone, `title` as its heading, `detail` under it and
`fix` as a second line ("What to do: ..."); anywhere else, as the short note, `title` alone, with the
whole Problem read out to a screen reader. The banner stays until the next command or until it is
closed. A Problem is only for a failure: what someone typed that can't be kept is answered 200 with
`Answer.errors`, which keeps the form open.

## Live sections

- **`Section.live`**: `{everySec, topic, pausable}`. While the section is in the window, the app asks for
  it again `everySec` seconds (1 to 300) after its last answer, or when the server's event stream says
  `topic`: one of the catalogue's `lists.liveTopics`, or a module's own `<module>.<name>`. A misspelt one
  is refused. It stops while the app is hidden, and while the person has paused it: `pausable` gives its
  heading a Pause button, which becomes Resume.
- **From a source.** An answer's `refresh_sec` (`SourceAnswer`, for a module) makes the section live for
  as long as it says so, whatever the page says. What is changing is asked for again; what has come to
  rest is left alone. There is no reread of a whole page.
- **After a command.** `Answer.refreshSec` and `refreshForSec` (`Answer::with_refresh_every(4, 120)`) ask for
  what `refresh` names again, that often and for that long: a computer that is waking is looked at every
  4 seconds for 2 minutes, then every 15 again.
- **In an app** all of it is `Rereads`: make one with each page, tell it of every `Answer` (`answered`),
  event (`changed`) and section (`done`), and ask it what is `due`, giving it `scene.refresh` and whether the
  window is hidden. `Document::apply` puts the answer in, and keeps what the person did: a pause, an open
  overview, a covered code that is shown, and controls marked `keep`.
- A job's progress is a live section whose server-sent nodes change: a `Progress`, then a result,
  with buttons the server disables while it runs. The app keeps no job state of its own.

## Sections that follow a switch

A section's `showIf` is `{name, equals?, not?}`, as a control's is, and names a control anywhere on the page.
Every section is sent; one that doesn't show has `hidden: true`, takes no room and has no stops. Give the
control `keep: true` and it holds its value while the page is open, through every reread, and is never saved:
"Show the desktop too". `Document::set_value` sets it and shows or hides what follows it.

## New components

Each may be written on the page or filled from a `source`; what an item's fields mean is in the reference.

- **`Progress`**: `value` and `max` (or no value, for "working"), `label`, `phase` ("Copying 3 of 9"),
  and `tone` once it is done or failed. A source that answers nothing shows nothing.
- **`Code`**: `text` with a `label`: a short code to type is drawn large, a longer text in a box, in letters of
  one width. `link` adds a QR code of an address. `copyable` gives it a Copy button. `covered` hides it, from
  screen readers too, until someone chooses Show (recovery codes).
- **`Table`**: `columns` (`key`, `label`, `align`, `sortable`, `descFirst`), at most 12, and a row for each item
  of its source: `Item.cells` by the columns' keys, `tone`, `actions` and where it goes. `sort` and `desc` are
  the order it is in. A sortable heading asks for the page with `sort=<key>` and `desc=1`, which reach the
  source as its sort. On a phone each row is its first cell with the others, and their headings, under it.
- **`LogView`**: a line for each item, the oldest first: `title` the text, `at` its time, `subtitle` where it is
  from, `tone` its level. It is `rows` high and scrolls by itself, standing at its newest line while `follow` is
  on. `keep` is how many lines it asks for (500). Make it `live` and `pausable` for a tail; a FilterBar and a
  SearchBox can aim at it.
- **A list of facts**: a `Table` with `"look": "facts"` draws no headings: the first column names each fact, the
  second says what it is, on as many lines as it needs. The same two columns on every device.
- **`Progress` on a card**: `"card": true` stands it on a card with its item's buttons, such as Stop, under it.
- **`Notice` from a source**: the first item's `title`, `overview` (the text), `tone`, `icon`, and `action` with
  `trailing` for the button's words. No item, no notice.
- **Buttons in a page's title row**: `actions` on the page, at most four `Button` sections. A page that opens with
  a Hero or a DetailHeader has its buttons in that instead.
- **`Countdown`**: counts down `seconds`, or to `until` (seconds since 1970, or a placeholder such as `{params.until}`), from when the page
  arrives, as "4:59", then runs `expired`, an action, once. A device's clock is often minutes out, so an app
  is told how long is left, never when. One that has run out before the page came runs nothing.
- **Groups in a Grid**: items in a row with the same `group` get a heading above them, and `Section.repeat` over
  `items` (`{"over": "items", "source": {"type": …}}`) draws a whole section for each item of a source.
- **Rows that open**: a `ListItem` with children shows them under it when it is opened (`expanded`
  says whether it starts open), like a duplicate's versions.
- **`SearchBox.target`**: the ID of a List the box filters as someone types, by its rows' title and
  subtitle, with no round trip. A target that is a section fed by a module source instead sends what
  was typed as the source's `query` parameter, through the section route, once typing pauses; the
  global search opens only from a SearchBox with no target.
- **Filters from a module source**: a `FilterBar` whose `target` is a section fed by a module
  source takes its filters from the facets the source declares (group, country, language), not a
  library's. A choice is sent as the source's parameter of the same name through the section route.
  A source in the SDUI module file declares them:
  `"facets": [{"param": "group", "label": "Group", "options": [{"value": "news", "label": "News"}]}]`,
  where `param` is one of the source's query parameters. Options that come from data name a source
  instead: `"options": {"source": "wittytuner.groups"}`. A SearchBox aimed at the source uses
  `{"param": "q"}` the same way. Where a source is answered by an api.json route, `witty check`
  confirms each `param` is a query parameter of that route.

## Not added

- **The layout editor's drag and drop (`Arranger`)**: for now, a `select` for each region does the
  same job. Dragging comes back as its own design if the editor needs it.
- **A wizard container (`Steps`)**: an answer's `replace` and `go` already step a page along.
- **A live preview of a look**: the editor shows the look's own `View`.

## Order

1. Controls: the new kinds (`list` waits for step 3), inputs, secrets, checks, conditions and save
   on change. Actions:
   `copy`, `download`, `upload`, `reauth`, `phrase`. And `Answer`.
2. `live`, `showIf` on a section, `Progress`, `Code`, `Countdown`, `SearchBox.target`, and filters from a module
   source.
3. `Table`, `LogView`, rows that open, the `list` control, and `path`'s picker screen in the
   server's own screens.

Each step lands with the catalogue, the JSON Schemas, validation, the normalised layout (which the
web is held to), the stage's drawing (which the client and WittyMediaPlayer paint) and tests.
