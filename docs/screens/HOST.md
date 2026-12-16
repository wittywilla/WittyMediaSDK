# What a host must do when it serves a page

`witty-screens` renders pages and never reads anything. These are the host's own duties.

## People and permissions

1. Find the profile from the session. Never take it from the request.
2. A `Resolver` answers only with what that profile may see. The library filters nothing: an item the
   resolver returns is shown.
3. Fill in the profile and device truthfully. Conditions such as `admin`, `can` and `kids` are decided
   from them during the render, so a section that isn't for someone never leaves the server.
4. Check permission again when a command runs. A button that isn't shown is no protection.

## Module files

1. Refuse a file that `validate_module` finds an error in, and say which.
2. Call `ModuleUi::resolve` with the module's routes before the file is used. Refuse the module if any
   operation is missing.
3. Answer a module's own data sources through the module system, with a time limit. When it fails,
   return `SourceError` for that source: the rest of the page is still shown.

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
