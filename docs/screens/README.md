# WittyScreens

WittyMediaServer's screens are data. A page says which parts it is made of and where their contents
come from; the server fills it in for one person on one device; the app draws the result. This is
called server-driven UI, or SDUI. WittyScreens is the SDK for it, and is part of the `witty` command.

- [Make a screen](#make-a-screen)
- [Check it](#check-it)
- [Serve a page](#serve-a-page)
- [Draw a page](#draw-a-page)
- [A profile's choices](#a-profiles-choices)
- [Change SDUI itself](#change-sdui-itself)
- [What a host must do](HOST.md)
- Reference, made from the schema: [components](reference/components.md), [cards](reference/cards.md),
  [data sources](reference/sources.md), [actions and commands](reference/actions.md),
  [problems](reference/problems.md)

## Make a screen

```sh
witty new tonight --template screens
cd tonight
witty screens edit screens.json
```

The editor opens in your browser. It shows the page on a phone, a tablet, a television and a desktop
at once, and checks it as you type. WittyStudio opens the same editor from its Screens tab. You can
edit the file in another program at the same time: the previews follow, and the editor never saves
over a change it hasn't seen.

Select a television preview and press the arrow keys to move as a remote does. Large text and right
to left are in the bar at the top, and so are a child's profile, missing data and failing data.

Put a `sdui.mock.json` beside the file to preview with your own sample data.

A module's button calls the module by naming an operation from its routes document:

```json
"commands": [{ "op": "tonight:pick", "label": "Pick for me", "call": "pickOne" }]
```

## Check it

| Command | What it does |
|---|---|
| `witty check` | Checks the whole module, its screens too |
| `witty screens check <file>` | Would a server take this file? |
| `witty screens lint <file>` | Is it good on every device? Adds accessibility, remote control, contrast and weight |
| `witty screens draw <file> --device tv` | Draws a page as an SVG picture |
| `witty screens frame <file>` | Draws a golden frame (`schemas/sdui/9/frames`) with its page inside, as an SVG picture |
| `witty screens docs [name]` | Explains a component, source or action |
| `witty screens test` | Runs the golden cases |
| `witty explain SD3001` | Explains a problem and how to fix it |

Every command takes `--json`, and fails with exit code 1 when something is wrong.

The limits a page is held to are in [budgets.json](../../schemas/sdui/9/budgets.json). A module's screens file
is at most 1 MB, with at most 96 pages, 256 commands and 128 data sources (`witty_screens::limits`).

## Serve a page

`witty_screens::render` turns a page into a document. It reads nothing itself: the server answers its
questions through the `Resolver` trait. Leave the `scene` feature off in a server, which draws nothing.

Send `etag(&document)` with a page. When it is asked for again, `diff` gives only what changed, and an
app applies it with `apply` without losing its place.

A module's file can also:

- have a full screen of its own, with a menu, looks and a way back: see [A world of its own](#a-world-of-its-own);
- draw a page without the app's bars: `"frame": "fullscreen"` on the page (the document's `page.frame`; its `layout.shell` and `regions` are left out);
- fold a kind of library into a menu entry: `"folds": ["games"]` on a `navigation` entry, so those libraries get no menu entries while it is shown;
- choose the card style of a kind of library: `"cardStyles": {"games": "case"}`, over the built-in one and under a section's own `cardStyle`.

A module's file must go through `ModuleUi::resolve` before an app sees it. That turns each `call` into a
method and a path.

## Draw a page

`Stage` does the layout, so a renderer does none. This is why a page looks the same everywhere.

```rust
let stage = Stage::new(&document, &window, &theme, &mut measure);
let scene = stage.scene(&view, &mut measure);
```

1. Measure text with `witty_screens_text::Text`, and draw with its fonts (`witty_screens_text::FONTS`,
   Inter). Every app, the editor and `witty screens draw` use it, so lines break in the same place
   everywhere.
2. Paint `scene.pieces` in order. A piece says where it goes and, with `when`, whether it is painted
   always or only while its node has focus, is pointed at or is pressed. Moving focus needs no new scene.
   Draw an `Icon` piece from `catalogue/icons.json` (`catalogue::icon(name)`, or the file itself): every
   app draws exactly these paths, SVG paths on a 24 by 24 square, filled with the piece's colour and scaled
   to its box. No app brings its own icons or draws a name differently, so an icon looks the same everywhere.
3. Fetch the pictures in `scene.wanted`, at the size it gives. Let go of those no longer in it.
4. Ask for a new scene when the view leaves `scene.covers`. A scene holds only what is near the window,
   so a library of 50,000 titles costs no more than one of 50.
5. Move focus with `scene.next`, and tell the view where it went with `view.focused`, so a row goes back
   to its last card when focus comes into it again. Scroll the page to `scene.reveal`: the very top
   for the first line of stops, so a hero's title isn't cut off. A row with `from_right` set (a
   language read from the right) moves its items right as it scrolls on. When `scene.still` is set,
   jump there instead of gliding: the person asked for less motion.
   Cards that load later (`render_section`) come with their section's focus group and order 0: put
   them after the cards the group has already.
   A press goes to `scene.stop_at(x, y, &view)`, which puts a row's own parts (a track's tick box, a
   button) before the row, so a press lands on the same stop in every app. Enter, a click and Space
   select a stop; F2 on a keyboard runs the stop's entry in `scene.renames`, when it has one.
6. Give `scene.access` to the platform's accessibility API. Row titles are `heading 2` and an item's
   title `heading 1`; what holds cards is a `list`, and each card a `listitem` with its `place`, which
   counts the whole list, also the part not yet in the scene. A tick box is a `checkbox` that says
   whether it is `checked`, and the track that is playing is `selected`. Every state is a field, never
   words in the label: `selected` (a chosen tab, season or filter, the open menu entry), `checked`,
   `expanded`, `disabled` (a control that can't be changed now) and `range` (a slider's `min`, `max`,
   `now` and `text`). A control row's control is its own entry, part `control`, whose role is
   `switch`, `checkbox`, `radio`, `combobox`, `slider` or `textbox`. Read the person's system settings into the
   `Window` you lay out in: `text_scale`, `bold_text`, `high_contrast` and `reduce_motion`. The layout
   measures and draws with them, so no app changes weights, colours or rings in its own painting.
   An app whose people point from afar, as in a headset, also sets `min_target`, in points (44 there): nothing
   that is pressed is then smaller either way, and the layout makes the room. Only a programme in a guide is
   still as wide as it is long. 0, as it is unless set, leaves every device its own sizes.
7. Draw a module's own view in the rectangle of its `View` piece. Never run its code in your process.
8. Controls, actions and what a command answers are in [admin-screens.md](admin-screens.md). An app
   works out conditions with `witty_screens::shown` and `enabled` (the stage already draws by them),
   sends a Form's values from `form_values`, and does what an `Answer` says, in its order.

`Stage::dock` is the bar at the bottom, or the sheet that takes its place.

### Games

A game's cover is drawn in the form the game came on when its item says which. The module chooses the form and the colour; WittyScreens knows no console.

- `form`: `cartridge`, `cartridge-wide`, `cartridge-notched`, `card`, `disc`, `box`, `tape`, `marquee` or `floppy`. Any other, or none, is a plain picture.
- `formColour`: `#rrggbb`. Without one, the theme's own surface.
- `images.poster`: the cover. It fills the label of the form, cut at its edges. Without it the label has a drawing and the game's name.

Cards of the styles `case` and `game` have the form, in a row and in a grid; a person can still choose spines or cartridges for a grid of `game`. `"cardStyle": "poster"` shows plain pictures instead.

A page can open with the game to go on with: a Hero with `"style": "continue"`. Its `title` is the small line over the name. It takes the first item of its source: `subtitle` is the line under the name, `actions` its buttons (up to three, the first the main one), and `images.screen` what was on the screen when it was left. Without that picture the frame has a drawing of its own.

```json
{
  "id": "7", "kind": "game", "title": "Lantern Run", "route": "/item/7",
  "subtitle": "Sixteen · played yesterday · 6 times",
  "form": "cartridge", "formColour": "#8f7cf2",
  "images": { "poster": "/api/covers/7", "screen": "/api/saves/7/picture" },
  "actions": [
    { "id": "resume", "label": "Resume", "icon": "play", "action": { "type": "navigate", "to": "/play/7" } },
    { "id": "details", "label": "Details", "action": { "type": "navigate", "to": "/item/7" } }
  ]
}
```

`"layout": "flow"` makes a Shelf a cover flow: the card with focus is in the middle, large, with its name and facts under it, and the others are turned aside. The scene's `turns` say which pieces are turned together, and `Pose` where each point of them is seen. They follow the row's offset, so moving the row needs a new scene only when another card comes to the front.

### What moves, and what is lit

- **Time.** Set `view.elapsed` to how many seconds ago the page came. A Countdown and a guide's line at now
  follow it, never the device's clock. `scene.ticks` says in how many seconds to draw again (0: nothing
  counts), and `Document::expired` what a countdown that ran out asks for.
- **Loading.** The pieces in `scene.pulses` stand for what is still coming. Paint them as strong as
  `loading(reduce_motion).seen(ms)` says.
- **Motion and elevation.** `motion("focus" | "reveal" | "page" | "layer" | "toast" | "value", reduce_motion)`
  says how long a change takes, its curve, and how far it slides or grows; with less motion asked for it is a
  short fade or nothing. `elevation("raised" | "layer" | "toast")` is the shadow of a surface, and `scene.raised`
  names the pieces that have one. All of it is the catalogue's `theme`: no app has times or shadows of its own.
- **A tinted picture.** A `Picture` piece with a `tint` is drawn in that one colour, by its own transparency.
- **A log scrolls by itself.** While focus is on one, give Up and Down to `scene.scroll` first; it answers false
  at the end, and focus goes on.

### Keys

A TimeGrid and a KeyLegend take `keys`: `{"key": "red", "label": "Record", "op": …}`, for `red`, `green`, `yellow`
and `blue` (a remote's A to D), `play`, `info` and `menu`, each with one of `to`, `native`, `op` and `copy`. On a
guide `{item}` in `to`, and a command's `item`, are the highlighted programme, and `{row}` its channel. Those with
a label stand in the key legend, where a pointer can press the ones that aren't about a programme.

Ask `Document::key_action(focused, key)` first for each of these keys. Without an entry of its own, `play` on a
guide plays the highlighted row. `Document::guide_move` answers a guide's own keys: a page of rows up or down, a
day back or on, and now.

A guide's `chooseSet` makes chips above it of the sets its source answers, or a FilterBar may aim at it. `logoLook`
is `auto`, `mono` (white on dark, dark on light) or `plate`; `showNames` puts a channel's name under its logo
(true), or leaves it out (false). A channel without a logo then has one drawn from its name.

A browser lays pages out with CSS, so it can't use `Stage`. It proves that it draws the same thing
another way: it writes the layout it made of every golden case, in the form `expected.layout` has, and
`witty screens test --layouts <folder>` compares them. It does the same for its frame: for every golden
frame it writes `<id>.frame.json`, in the form of that frame's `layout` in `frames.json`
(`NormalisedFrame`): the page's insets, where the fixed parts are, and every entry with its focus group,
its place in it, its role, label and state. Which entries fit in a bar and which go under More depends
on how wide their words are, so those layouts are measured with Inter, the letters the browser draws
with too.

## The frame

The frame is everything around a page: the main menu and the regions (the server's name, nav, search,
You, the clock, the dock, the key legend, the status bar and the system dock). `Frame` lays it out, so
every app draws it the same, in every look and menu style, on every device.

```rust
// Once, and again when the menu, the window, the look or the server's name changes.
let frame = Frame::new(&menu, &shell, &window, &theme, &server, &mut measure);
// For each page: lay it out in the window the frame leaves it, and paint the frame over it.
let stage = Stage::new(&document, &frame.page(Some(&document)), &theme, &mut measure);
let page = stage.scene(&view, &mut measure);
let over = frame.scene(&state, Some(&document), &mut measure);
```

1. `menu` is the navigation the server sends (`render_navigation`), `shell` its `menu.shell` (the look's
   menu style on this device and where the regions are), and `server` the server's name as the server
   sends it, in styled parts (`ServerName`, `NamePart`, `NameColour`). Draw the name exactly as its parts
   say: a part's colour comes before the accent, which comes before the frame's own name colour.
2. `frame.page(doc)` is the whole screen, with insets where the frame takes room. The page is laid out on
   the screen, from its top left, so a hero runs up under a bar the way the website's does. A page whose
   document has no `layout.shell` (`"frame": "fullscreen"`) has no frame: give it the screen.
3. Paint the page's scene first and the frame's over it. A menu that opens (a rail, a library's drawer,
   More, a group) lies over the page and changes nothing in it.
4. `FrameState` is what the frame shows now: the current entry (`current`, and `route` for a drawer's
   view), whether a rail is `open`, the library whose `drawer` is open, whether `more` is open, the open
   `group`, the `clock`'s text and how far the menu is `scrolled`. The app keeps it, and asks for a new
   frame scene when it changes. Nothing else is laid out again.
5. Every entry is a stop in a focus group named `frame.<region>` (`frame.nav`, `frame.nav.more`,
   `frame.nav.group`, `frame.nav.drawer`, `frame.brand`, `frame.search`, `frame.profile`,
   `frame.systemDock`). The current entry is `selected` in `scene.access`, and More, a group or a rail
   says whether it is `expanded`. `frame.pick(&scene, stop, &mut state)` says what selecting a stop does:
   an action to carry out, or `None` when it only opened or closed something.
6. Moving focus: inside the frame, `scene.next`. From the page, moving `frame.edge()` (Up to a bar at the
   top, Left to a side menu, mirrored for a language read from the right) past the page's last stop goes
   into the frame, to `frame.enter(&scene, &state, from, &view)`: the current entry, else the nearest
   stop that way (`Scene::towards`). Moving back out goes to the page's stop nearest the frame's
   (`Scene::towards` on the page's scene). When `frame.back_to_menu()` (a television), Back on a page
   goes to the menu before it goes back.
7. `frame.dock_at(doc, width, height)` is where the page's dock (`Stage::dock`, as wide and high as its
   `DockScene` says) goes: at the foot, above a bar there; under the bar at the top; or, when the look puts
   it at the side, a column at the end edge that the page's window leaves room for.
8. A view that goes on in a corner (`FrameState.corner`) is at `frame.corner_at`. A drag moves it with
   `move_corner`; its Move button lets the arrow keys do so, through `nudge_corner`, which an app asks before it
   moves focus. Its `place` is a share of the room, so it stays in a window of another size; keep it for the
   next time, and turn `moving` off at Back.
9. A language read from the right mirrors the frame: a side menu is on the right, a bar's tabs run from
   the right. Text scale grows the bars; the window's insets (a notch, a system bar) are kept clear.

The golden frames in [frames](../../schemas/sdui/9/frames) show every menu style on its devices with a page
inside; `witty screens test` holds them to [frames.json](../../schemas/sdui/9/frames.json), and
`witty screens frame <file>` draws one. What the frame may cost is `frame` in
[budgets.json](../../schemas/sdui/9/budgets.json).

### The frame in a browser

A browser can't run `Frame` as Rust, so `crates/witty-screens-wasm` builds it as WebAssembly:
`crates/witty-screens-wasm/build.sh <folder>` writes an ES module, `witty_screens.js`, with its `.wasm`.
CI says what it weighs next to `frame.wasmGzipBytes` in `budgets.json`: downloaded once and kept.

```js
import init, { Frame } from './witty_screens.js';
await init();
const ctx = new OffscreenCanvas(1, 1).getContext('2d');
// The frame only asks how wide one line is: measure it with Inter, as it is drawn.
const measure = (text, size, weight) => { ctx.font = `${weight} ${size}px Inter`; return ctx.measureText(text).width; };
const frame = new Frame(menu, shell, window, theme, server, measure); // each as JSON text
const scene = JSON.parse(frame.scene(state, doc)); // paint its pieces, wire its stops and access
const corner = JSON.parse(frame.cornerAt(state, doc)); // {card, view} or null: draw the view in view
// The page's dock: a bar the window's width, or a column sideDockWidth(doc) wide when the shell's
// placements.dock.position is "side"; dockAt says where it goes.
const dock = JSON.parse(frame.dockAt(doc, width, height)); // {x, y, w, h} or null
```

A guide's looks have typefaces of their own: `measure` gets the family last (`body`, `display`, `narrow`,
`mono` or `serif`), and `Witty Narrow`, `Witty Mono` and `Witty Serif` are the fonts for the last three,
in the same folder. `guideLook(look, theme)` gives a look of live TV whole, all worked out, and
`guideThumb(look, theme, width, height)` the boxes of a small picture of it.

Load `crates/witty-screens-assets/fonts/Inter.woff2` as the web font before the first frame, with
`font-weight: 100 900` in its `@font-face`: the same Inter the apps embed, one file for every weight, its
optical size held at 14 so the browser can't change it with the text's size. Serve it, not another
Inter. Measured that way, every golden
frame comes out the same as the Rust apps' own. A package built with `--golden` adds `Frame.golden`,
`Frame.normalise` and `goldenDocument`, to write `<id>.frame.json` for `--layouts`; a page never loads that one.

## A world of its own

A module can have up to four **worlds**: a full screen with its own menu, look and background instead of the server's, and
one way back that every world has in the same place. Say what they are in `worlds` of the module's screens file, and put a page
in one with `"world": "<id>"`. A menu entry of the server's opens it like any other place.

```json world
{
  "sdui": 9,
  "module": "wittyplay",
  "worlds": [{
    "id": "play",
    "title": "Play",
    "icon": "game",
    "home": "/page/wittyplay",
    "menu": [
      { "id": "home", "label": "Home", "icon": "home", "route": "/page/wittyplay" },
      { "id": "together", "label": "Together", "icon": "users", "route": "/page/wittyplay-together",
        "when": { "not": { "profileKind": ["kids"] } } }
    ],
    "nav": { "tv": "dock", "phone": "bottomTabs" },
    "themeSetting": "worldTheme",
    "accentSetting": "worldAccent",
    "backgroundSetting": "worldBackground",
    "themes": [
      { "id": "glow", "label": "Blue glow", "scheme": "dark",
        "seeds": { "bg": "#0b1024", "bg2": "#141b38", "bg3": "#1d274d", "bg4": "#2a3767", "fg": "#f2f5ff", "fg2": "#c6cff0",
          "fg3": "#a9b4de", "accent": "#5ce0b8", "danger": "#ff9aa4", "ok": "#5ce0b8", "warn": "#ffc861" },
        "radius": 16, "controlRadius": 24, "focusWidth": 3,
        "background": { "kind": "glow", "colours": ["#2b4dff", "#7a3cff", "#5ce0b8"], "moves": true },
        "values": { "rows": 7, "clock": "left" } },
      { "id": "paper", "label": "Paper", "scheme": "light",
        "seeds": { "bg": "#f6f1e7", "bg2": "#fffdf8", "bg3": "#efe8da", "bg4": "#e2d9c6", "fg": "#2b2620", "fg2": "#544c41",
          "fg3": "#696052", "accent": "#8a3b12", "danger": "#a3222f", "ok": "#1f6b3a", "warn": "#7a5200" },
        "radius": 6, "heading": "serif",
        "values": { "rows": 9, "clock": "right" } }
    ]
  }],
  "settings": [{ "id": "wittyplay-look", "title": "Look", "groups": [{ "rows": [
    { "key": "worldTheme", "kind": "enum", "label": "Look", "scope": "profile", "default": "glow",
      "options": [{ "value": "glow", "label": "Blue glow" }, { "value": "paper", "label": "Paper" }] },
    { "key": "worldAccent", "kind": "colour", "label": "Accent", "scope": "profile" },
    { "key": "worldBackground", "kind": "enum", "label": "Background", "scope": "profile", "default": "moving",
      "options": [{ "value": "moving", "label": "Moving" }, { "value": "still", "label": "Still" }, { "value": "plain", "label": "Plain" }] }
  ] }] }],
  "pages": [
    { "id": "wittyplay", "kind": "custom", "title": "Home", "world": "play",
      "keys": [{ "key": "y", "label": "Together", "to": "/page/wittyplay-together" }],
      "sections": [
        { "id": "hello", "component": "Text", "props": { "text": "{greeting}, {user}", "role": "pageTitle" } },
        { "id": "again", "component": "Shelf", "props": { "title": "Play again" }, "source": { "type": "recommended" } }
      ] },
    { "id": "wittyplay-together", "kind": "custom", "title": "Together", "world": "play",
      "sections": [{ "id": "all", "component": "Grid", "source": { "type": "recommended" } }] }
  ]
}
```

**The menu** has up to eight entries, all to pages of the same world. An entry is left out for whoever its `when`, its
`parental` switch or the page it opens isn't for. `nav` says how each device draws it: `dock` (round buttons at the foot),
`bottomTabs`, `topTabs`, `rail` or `sidebar`. Left out it is `bottomTabs` on a phone and `dock` elsewhere. On a television and a
headset the dock shares one band with the page's keys: the current entry has its name beside its icon, another's comes up over it
while it has focus, and keys there is no room for are left out, the page's own last. `width` (960 to
1600 points) is the widest the content gets in the middle of a wide window; a television's fills the screen.

**The way back** reads "Back to" and the server's name in its own colours. The frame draws it, never the module, and nothing
lies over it. Up from the page's first row goes to it. In an app without a server there is none.

**A theme** is written as the server's looks are: `seeds`, and `overrides` for single colours. `radius`, `controlRadius` and
`focusWidth` are its corners and its focus ring; `body` and `heading` are `plain`, `narrow`, `mono` or `serif`. Behind the pages is
a `background`: `plain`, `gradient` (two colours), `glow` (up to three) or `picture` (a file of the package). A glow and a
picture are drawn only as strong as every text can be read on; a gradient that can't be read on is an error of `witty check`, as
is any text of a theme below 4.5:1. `values` are up to 40 plain words, numbers and switches for the module's own views: see
[VIEWS.md](../VIEWS.md).

**What a person chose** is in settings of the module that each person sets: a theme's `id`, an accent as `#rrggbb`, and for the
background a theme's `id`, `still`, `moving` or `plain`. None of it is trusted: an accent is moved until it can be told
from the page, and a theme that isn't there is the first one.

**Keys.** A page's `keys` work wherever focus is: `x`, `y`, `l1`, `r1`, `start` and `select` of a controller besides those a
KeyLegend has. `x` and `blue` are one key, as are `y` and `yellow`, `start` and `menu`, `select` and `info`.

What an app does:

1. The document has the world in `layout.shell.world` and its look in `theme.world`, so `Frame::new(&menu, &shell, …)` with the
   document's own shell and `theme.scoped(&document.theme)` draws it. Make that frame again when the world, or its theme, changes.
2. `frame.leads(towards)` says whether focus may leave the page that way, and `frame.enter_towards` where it goes.
   `frame.leaves` says whether it goes from the frame back onto the page.
3. Back goes one page back. On the world's first page (`world.atHome`), and for the action `{"type": "back", "to": "server"}`,
   it leaves: `way_back` finds the last place outside of a world in the app's history, and without one the app goes to `/`.
   What plays goes on.
4. A server answers `Resolver::setting` and `Resolver::world_picture`.

## A profile's choices

A profile's choices are sent with the request, so every app draws them the same.

- Spacing for every page: `density` in the request (compact, comfortable or spacious). A page uses its own
  personal density first, then the profile's, then its own.
- Libraries on a television's top menu: `top` (library IDs, in order), kept with the menu's personal changes.
- Menu groups and overflow: `grouped` puts entries under headings (a kind of library, Pages, Settings);
  `overflow` is `more` or `scroll`.
- Player and music settings: `Settings` (`settings.rs`, `schemas/sdui/9/settings.json`) holds `PlayerLook` and
  `MusicLook`. The layout draws none of it; every app reads the same keys, so a profile's choices follow it.
- Game shelves: personal `view` `cases`, `carts` or `spines` for a Grid whose cards are game cards. They are
  the card styles `case`, `cart` and `spine`, sized in every device profile.

## Change SDUI itself

The Rust types in `crates/witty-screens` and the catalogue in `schemas/sdui/9/catalogue` are the source.
The JSON Schemas, the TypeScript types, the reference and `text.json` (every English text, for
translators) are made from them:

```sh
witty screens gen          # write them
witty screens gen --check  # fail if any is out of date, as CI does
witty screens test --bless # accept what the golden cases now give; read the diff before you commit it
```

There is one version number, 9. A renderer draws exactly one version. A change that an older renderer
would draw wrongly raises the number, and every renderer moves to it in the same release.
