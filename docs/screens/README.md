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
"commands": [{ "op": "tonight.pick", "label": "Pick for me", "call": "pickOne" }]
```

## Check it

| Command | What it does |
|---|---|
| `witty check` | Checks the whole module, its screens too |
| `witty screens check <file>` | Would a server take this file? |
| `witty screens lint <file>` | Is it good on every device? Adds accessibility, remote control, contrast and weight |
| `witty screens draw <file> --device tv` | Draws a page as an SVG picture |
| `witty screens docs [name]` | Explains a component, source or action |
| `witty screens test` | Runs the golden cases |
| `witty explain SD3001` | Explains a problem and how to fix it |

Every command takes `--json`, and fails with exit code 1 when something is wrong.

The limits a page is held to are in [budgets.json](../../schemas/sdui/9/budgets.json).

## Serve a page

`witty_screens::render` turns a page into a document. It reads nothing itself: the server answers its
questions through the `Resolver` trait. Leave the `scene` feature off in a server, which draws nothing.

Send `etag(&document)` with a page. When it is asked for again, `diff` gives only what changed, and an
app applies it with `apply` without losing its place.

A module's file can also:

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
   language read from the right) moves its items right as it scrolls on.
   Cards that load later (`render_section`) come with their section's focus group and order 0: put
   them after the cards the group has already.
6. Give `scene.access` to the platform's accessibility API.
7. Draw a module's own view in the rectangle of its `View` piece. Never run its code in your process.

`Stage::dock` is the bar at the bottom, or the sheet that takes its place.

A browser lays pages out with CSS, so it can't use `Stage`. It proves that it draws the same thing
another way: it writes the layout it made of every golden case, in the form `expected.layout` has, and
`witty screens test --layouts <folder>` compares them.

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
