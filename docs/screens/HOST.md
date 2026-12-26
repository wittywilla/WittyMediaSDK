# What a host must do when it serves a page

`witty-screens` renders pages and never reads anything. These are the host's own duties.

## People and permissions

1. Find the profile from the session. Never take it from the request.
2. A `Resolver` answers only with what that profile may see. The library filters nothing: an item the
   resolver returns is shown.
3. Fill in the profile and device truthfully. Conditions such as `admin`, `can` and `kids` are decided
   from them during the render, so a section that isn't for someone never leaves the server.
4. Check permission again when a command runs. A button that isn't shown is no protection.

## What each source leaves out

The library shows whatever a source gives, so a title someone can't open must never be in an answer: not its
name, not its picture, not a count that includes it. When the server can't tell whether someone may open
something, such as a rating it doesn't know for a person with limits, it is left out.

| Source or list | What it must leave out |
|---|---|
| A module's source with `home` | The host filters what the module answers, item by item, as it does for every module source. A module that is off, or not for this person, isn't asked. One with `parental` has a row only when `RenderContext::switches_on` holds `<module>.<switch>`: fill it with the switches that are on for this person. |
| `games` | Games over the person's limits, and all of them when games aren't allowed. The `platform` filter's choices count only what is left. |
| `playlists` | Other people's private lists, and lists with nothing this person can play. The number of songs, the picture and the length are those of the songs they can play. |
| `musicVideos` | Videos over the person's limits. The flag `hasMusicVideos` is about the ones that are left. |
| `brands` | A studio, network or service with no title this person can open. Its count is of the titles they can. |
| `categories` (a repeat) | A category with no title this person can open: its name alone can say too much. |
| `collections` and `continueWatching` with `library` | The same as without it. A collection's picture is never made of titles that were left out. |
| `facts`, `notes`, `scenes`, `itemTask` | Everything, when the person can't open the title itself: answer not found, not an empty list. |
| `facts` | Paths, file names and hosts, for anyone but an administrator. Names of other titles the person can't open. |
| `scenes` | Stills when the server has none; never a placeholder that names a scene. The `play` action, for someone who may see the title and not play it. |
| `itemTask` | Everything, for anyone but an administrator. |

- `hasShelves` and `hasMusicVideos` are false unless the server worked them out for this person.
- `queue.play` is told what to play by its `item`, and by the page it comes from:

  | Sent from | `item` |
  | --- | --- |
  | The page `library` | The music library's number |
  | A playlist's or a collection's page | `collection-<n>`, never the number alone |
  | An album's or an artist's page | Its number |

  A page about one of the last three gets Play and Shuffle from its subject's `kind` and `id`, when `can` has
  `play`: leave that out of a list with nothing in it that this person can play.
- `queue.play` puts only what the person can open and play in the queue, and checks it again when it runs:
  the page's button is no permission. With nothing left it answers with an error and leaves the queue alone.
- An error's words never name what was left out.

## Module files

1. Refuse a file that `validate_module` finds an error in, and say which.
2. Call `ModuleUi::resolve` with the module's routes before the file is used. Refuse the module if any
   operation is missing.
3. Answer a module's own data sources through the module system, with a time limit. When it fails,
   return `SourceError` for that source: the rest of the page is still shown.

## Module views

A module declares its web views once, in its manifest (`views.<name>` in witty.json, with a `title`).
Its screens file declares none. A page names one in a `NativeView` as `<module>.<name>`.

1. Tell the `ModuleSet` each module's views after building it:
   `ModuleSet::new(uis).with_views("wittyphotos", [("timeline", "Timeline")])`, with the (name, title) of
   each view in the manifest. A view's ID is `<module>.<name>` and its label is the title, or the name when
   there is none. The editor's choices, the catalogue's `lists.nativeViews` and the check that a
   `NativeView` names a view that exists all come from these. Without them a module's views don't exist.
   `validate_module(ui, module, views, library_kinds)` takes the same pairs. The `witty screens` tools read them from the
   witty.json beside the screens file.
2. Put `moduleViews` in the request's `capabilities` only for an app that can host a module's view in a
   sandboxed web view. The `NativeView` is then sent with its `view`, its resolved `library` and its other
   properties, and without its children. For any other app, or a view the module set doesn't have, the
   children stand in, as for a built-in view the app lacks. Built-in views (`coverFlow`) are
   still told with `nativeViews`.
3. A `NativeView` that names a module view must have children: they are what an app without web views,
   such as Apple TV, draws. `witty screens lint` reports one without (SD3007).

## Libraries of a module's own kind

A module declares its kinds of library in its manifest (`extends.scan.libraryKinds`).

1. Tell the `ModuleSet` them with `with_library_kinds(module, kinds)`, after the views. A page's
   `match.libraryKind`, a condition, a repeat over libraries, `folds` and `cardStyles` may then name one.
2. When a library is opened, the administrator's page for it comes first, then `ModuleSet::library_page(kind)`:
   the module's own library page for the kind. Without either, the built-in library page.

## What a request passes on

- A page's route takes `item`, `name`, `of` (the thing the page is about) and `tab` (the tab that is open). Put them
  in the request's params, so every link the page makes to itself keeps them. Any other query value the page
  uses reaches it the same way.
- A title's `kinds` (such as `dvd-iso`) go in `Item.kinds`: a module's button with `kinds` is only on a title that
  has one of them.
- A module opens its own settings with `Action::module_settings(module)`, or `"native": "moduleSettings"` on a page.
  `item` is the module's ID, which the render fills in for its own pages.
- A section that is asked for again goes through the section route, at the `live.url` the render wrote.

## Module views in an app

What an app does with a module view in a `NativeView`:

- The render adds what the page was opened with to them: `tab`, `of`, `item` and whatever else the page's
  kind or the module's route declares, where the section doesn't set the same name itself. A page opened at
  `?tab=albums` so reaches its view. The server gives them as the request's `vars` and `params`.
- It draws the module's view in its sandboxed web view for that module, over the view bridge.
- The `NativeView`'s properties (`library` and the rest, after `view`) are the `params` of the bridge's
  `hello` result: what opened the view.
- An app that can't host web views leaves `moduleViews` out and draws the children.

## The frame

Every app lays the frame around a page out with `Frame` (see the README's "The frame"). What it needs
from the server:

1. The menu, from `render_navigation`, with `shell` set to `shell_for(look, form factor)` and the
   administrator's and the profile's region placements merged in (`merge_placements`). The menu's
   `overflow` (`more` or `scroll`) and the profile's `grouped` choice say what a bar does with entries
   that don't fit.
2. The server's name in styled parts (`ServerName`): its plain `name`, the `parts` the administrator
   coloured (`accent`, `bold`, or a `color` that is a theme token, a hex colour or a gradient), and the
   badge: `mark` where the owner chose letters, else `picture`, else WittyMediaServer's logo (`LOGO`), never a
   letter nobody asked for. An app draws the parts exactly; one without parts draws the name in the frame's
   name colour.
3. A page's `regions`: the status bar's items and the system dock's entries, which the frame draws when a
   page has them.
4. A library's drawer (`drawer` on its menu entry: its views and how many titles it holds), for menu
   styles that open one.

## The look of live TV

`tv_look` says which look the guide has, and whatever else shows channels: what the person chose, the chosen theme's
`tvTheme`, what the owner of the server chose (or the page says), that of the app's look (the experience), then modern.
Set `RenderContext::tv_theme` to the theme's, and `experience`. A source sends `look` in its `options` only when the
person chose one, and the owner's choice as `ownerLook`: sending "modern" for nobody's choice takes the guide away from
the theme.

`guide::tv_theme(look, theme)` gives everything a look is, with what a person changed in it, as one struct with a JSON
form: its shape, its colours, and what a player draws over a picture with (`panel`, `shape.banner`, `shape.badge`,
`shape.motionMs`; `shape.titleFamily`, `shape.titleWeight` and `shape.titleScale` set a programme's name). `look` is a
TimeGrid's own `look`, or the person's choices by the names of a TimeGrid's properties: `{"look": "satellite",
"clockSide": "end", "colors": {"accent": "#33CCFF"}}`. A name that is no look is modern. All text in it reads on what it
is on, whatever was chosen. `guideLook` gives the same in the browser.

Set `RenderContext::viewport`: a window more than twice as wide as it is high gets more hours. The source is then asked
again with another `from` and `to` when the person has a `span` of their own.

## Versions

An app says which SDUI version it draws. When it isn't the server's `VERSION`, answer with an error that
says which side is older, not with a page. The app then shows its own "update the app" or "update the
server" screen. This is the one screen every app must have built in. The name of the header, and that
error's code, belong to the server's API document.

## Speed

1. The catalogue is loaded once, on first use, and holds about 1.9 MB. Load it while starting.
2. Answer the sources of a page at the same time, not in turn.
3. Send `etag(&document)`. Answer 304 when it matches.
4. Caches are kept for each profile, device and language, and are bounded. Never share a rendered page
   between profiles.
5. Keep the last document of a page that is open, and send `diff(&old, &new)` when that is smaller. An
   app that can't apply it asks for the whole page.
6. Give each picture's size, so an app can ask for one no larger than it draws.
