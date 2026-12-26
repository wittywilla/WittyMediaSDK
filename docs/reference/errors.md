<!-- Made by witty-engine from the schemas. Don't edit it: WITTY_GEN=write cargo test -p witty-engine -->

# Error codes

Every tool of WittySDK reports these. `witty explain <code>` prints the same.

## SD1001

**File can't be read.** The SDUI file named isn't there, or can't be opened.

What to do: Check the path, and that the file is in the module's folder.

## SD1002

**Not JSON.** An SDUI file is JSON. This one stops being JSON at the place shown.

What to do: Look just before the place shown for a missing comma, quote or bracket.

## SD1003

**Not an SDUI file.** The file is JSON, but not one of the three kinds: a module's screens file (it names a module), one page (it has sections), or a rendered document (it has a root).

What to do: Start a module's file with "sdui": 9 and "module".

## SD1004

**Another version of SDUI.** The file is written for another version of SDUI. There is one version, and a server takes only its own.

What to do: Change "sdui" to the version named, and fix what the check then finds.

## SD1010

**Unknown property.** The schema is closed: a property it doesn't list does nothing in any app, and is nearly always a spelling mistake.

What to do: Correct the name, or take it out. `witty screens docs` lists each component's properties.

## SD1011

**Wrong type of value.** The value isn't of the type every app reads there, such as a number written as text.

What to do: Write the value as the type named.

## SD1012

**Value not allowed.** The property takes one of a fixed list of values, or a number in a range, and this isn't one.

What to do: Use one of the values listed in the catalogue.

## SD1013

**Something required is missing.** Apps can't draw this without the property named.

What to do: Add the property.

## SD1019

**Doesn't fit the schema.** The file breaks a rule of the published JSON Schema.

What to do: Compare it with the schema at the place shown.

## SD1020

**Screens file too large.** A module's screens file is at most 1 MB. A server refuses a larger one at install, whatever is in it.

What to do: Take out what is written twice: use a component of the module's own for a section many pages have, and keep pictures and long texts in files of their own.

## SD1100

**Refused by the catalogue.** The file fits the schema but not the catalogue's rules: a name that doesn't exist, a source on the wrong kind of page, an ID used twice. A server refuses it at install.

What to do: Follow the fix given with the problem.

## SD1101

**Probably not what was meant.** The server takes the file, but this part of it does nothing, or not what it looks like.

What to do: Follow the fix given with the problem.

## SD1200

**Page can't be drawn.** The page was drawn with sample data, as a server draws it, and that failed.

What to do: Fix the problems reported before this one, then check again.

## SD2001

**Nothing to read out.** A person using VoiceOver, TalkBack or a screen reader lands on this and hears nothing, because it has no title or label.

What to do: Give it a title or label.

## SD2002

**Picture without a description.** A picture that says something needs words for people who can't see it. A picture that is only decoration has an empty alt, written out, so the choice is clear.

What to do: Set alt to what the picture shows, or to "" if it is decoration.

## SD2003

**Row without a name.** Rows, grids and tabs are announced by their title. Without one a person hears "list" and has to open it to find out what it is.

What to do: Give the section a title.

## SD2004

**Colours too close to read.** Text needs a contrast of at least 4.5 to 1 with what is behind it (WCAG 2.2, level AA). These two colours of the module's theme are closer than that.

What to do: Make one lighter or the other darker.

## SD2005

**Two buttons with one name.** Two buttons of one section have the same words and do different things, so by ear they can't be told apart.

What to do: Name each for what it does.

## SD2006

**Title is cut short.** The title is longer than a device shows, so it ends in an ellipsis there. Translations are often a third longer still.

What to do: Shorten the title, and put the rest in a subtitle or a Text section.

## SD3001

**Nothing to select on a television.** A television is driven by a remote, which can only go where something takes focus. This page has nothing that does, so it can't even be scrolled.

What to do: Give it a button, a row with items or a list whose rows take focus (focusable).

## SD3002

**Broken focus order.** Focus order counts from 1 with no gap and no number twice. With either, a remote skips something or gets stuck.

What to do: Number the nodes that take focus in reading order. A server does this itself: a document with this problem was made by hand.

## SD3003

**No single starting place.** Exactly one node is where focus starts. With none or several, each app starts somewhere else.

What to do: Mark one node default.

## SD3004

**Web link on a television.** Televisions have no browser, so a button that opens a web address does nothing there.

What to do: Show a QR section on televisions instead, or limit the section to other devices with when.

## SD3005

**View with nothing in its place.** A module's own view is drawn only by apps that have it. Everywhere else the NativeView shows the sections inside it, and this one has none, so people see an empty space.

What to do: Put sections inside the NativeView for the apps that don't have the view.

## SD3006

**A remote can't get there.** From where focus starts, no press of left, right, up or down leads to this. A person with a remote can't select it.

What to do: Move the section, or make its neighbours selectable.

## SD3007

**Module view with nothing in its place.** A module's web view is drawn only by apps that can host web views, such as a browser or a phone. A television app without a web view shows the sections inside the NativeView instead, and this one has none, so people there see an empty space.

What to do: Put sections inside the NativeView for the apps that can't draw web views.

## SD4001

**Never shown.** The section was on no device when the page was drawn with sample data for a grown-up, a child and an administrator.

What to do: Check its condition and where its component is available.

## SD4002

**Blank when there is nothing yet.** When every data source is empty, as on the day a module is installed, the page shows nothing at all.

What to do: Give a section emptyText, or add a Notice or Text that explains how to start.

## SD4003

**Page is too large.** The drawn page is larger than apps accept, or close to it, so it is slow to open on a phone.

What to do: Use fewer sections, or lower the limits of their sources.

## SD4004

**Sections left out.** The page has more sections than a device is sent, so the last ones are missing there.

What to do: Split the page, or use Tabs.

## SD4005

**Too many pictures at once.** A slow computer or an old television has to fetch, decode and hold every picture near the window. This page asks for more than such a device keeps in memory.

What to do: Use smaller cards, fewer rows near the top, or a style without pictures.

## SD4006

**Heavy page.** The page has more parts than a slow computer reads and draws without a pause.

What to do: Lower the limits of its sources: a long row asks for the rest when someone scrolls there.

## SD4007

**Everything is fetched at once.** Many sections ask for their data before the page shows anything, so on a slow computer it opens late.

What to do: Put what people look at first at the top. Sections past the first few are fetched when they come near.

## SD4008

**Refreshes too often.** The page asks the server again every few seconds. That keeps a small computer, and the server, from ever being idle.

What to do: Ask less often: 30 seconds or more, or not at all.

## SD4009

**A command no one serves.** Something on the page, written or from the sample data, runs a command that is neither one of the catalogue's nor this module's own. Pressing it gets an answer of 404.

What to do: Use a command from the catalogue, such as settings.save, or declare it in the module's commands as &lt;module>:&lt;op>.

## SD5001

**Renderer draws it differently.** What this build makes of the case isn't what the case says, so screens would look different from the ones that were agreed.

What to do: Compare the two at the place shown. When the change is meant, write the cases again with --bless and look at the difference.

## WM1001

**No manifest.** Every module has a witty.json at its root. It tells a host everything it needs to know before any of the module's code runs.

What to do: Run the command in the module's folder, or make a module with: witty new

## WM1002

**Unreadable JSON.** The file isn't valid JSON, so nothing in it could be checked.

What to do: Fix the syntax at the line shown. JSON has no comments and no trailing commas.

## WM1003

**Doesn't match the schema.** The manifest has a field that isn't in its schema, or a value the schema doesn't allow. A host refuses such a module.

What to do: Compare the field with the schema: witty schema manifest. An editor that reads $schema shows the allowed values as you type.

## WM1004

**Missing file.** The manifest names a file or folder that isn't in the module, or that leads out of it.

What to do: Add the file, or correct the path. Paths are relative to witty.json and use forward slashes.

## WM1005

**Unknown process.** A job, check, scan hook, feature or migration names a process that isn't in processes.

What to do: Name one of the module's processes, or add it.

## WM1006

**Unknown view.** An entry opens a view that isn't in views.

What to do: Name one of the module's views, or add it.

## WM1007

**Unknown operation.** An entry calls an operation that isn't in the module's routes document, so picking it would always fail.

What to do: Use an operationId from the routes document, or add the operation.

## WM1008

**Duplicate id.** Two entries of the same extension point have the same id. Hosts and apps tell entries apart by it.

What to do: Give each entry an id of its own.

## WM1009

**Nothing runs it.** The manifest declares something only a process can answer, and the module has no process for it.

What to do: Add a process named main, or remove what needs one.

## WM1010

**A job that never runs.** The job has no schedule, doesn't run at start and can't be started by hand.

What to do: Give it every, at, after, atStart or byHand.

## WM1011

**Extensions that nothing sends.** The scan hook lists file name endings but doesn't set identify, so the host would never send those files to the module.

What to do: Set identify to true, or take extensions out.

## WM1012

**Facets that nothing fills.** The scan hook declares facets but doesn't set describe, so nothing would fill them in and they would always be empty.

What to do: Set describe to true and put each facet's id in the fields of the answer, or take facets out.

## WM1013

**Unknown settings scope.** A property of the settings schema has an x-witty-scope the host doesn't know. A host would treat the setting as the server's, and people would never see it.

What to do: Use "person" for a setting each person sets for themselves, "server" for one an admin sets, or leave x-witty-scope out.

## WM1014

**A setting each person sets can't be secret or required.** A property with "x-witty-scope": "person" is marked secret (x-witty-secret or writeOnly) or listed in required. People's own settings are shown to them and can be left unset, so they can't hold secrets or have to be there.

What to do: Take x-witty-secret, writeOnly or the property's name in required away, or make it a server setting: an admin enters secrets and values that must be there.

## WM1015

**A picture host that isn't an https origin.** views.&lt;name>.images lists the outside hosts a view may load pictures from. Each must be an origin: https://, a host name in lower case and perhaps a port, with no path, query, user name or wildcard, because it is put into the view's content rules as it is. At most 8.

What to do: Write each as https://host or https://host:port, such as https://tiles.example.org. A host without https can't be listed.

## WM1016

**A view gives something but isn't a dialog.** views.&lt;name>.gives says what a view hands back to whoever opened it, which only a dialog does: the app opens it over what the person was doing and takes its result when it closes.

What to do: Set display to "dialog" on the view, or take gives out.

## WM1017

**A socket route that can't be one.** A route says x-witty-socket, which makes it a WebSocket a view opens with the bridge's socket. A socket is opened with GET, and only for a person or a ticket, so the route has to be GET with x-witty-auth user or ticket (host is for the host's own reads, never a person), and x-witty-socket has to be true.

What to do: Make the operation GET with x-witty-auth user or ticket, or take x-witty-socket out.

## WM1018

**Ports that can't be bound.** A permission lists ports the module may bind on the home network, and a range runs backwards, overlaps another of the same protocol, or the module asks for more than 4 ranges or 1024 ports in all. A host can't give the module that.

What to do: Give each range from at most to, keep them apart, and ask for no more than 4 ranges and 1024 ports. A module that needs many ports may use a smaller range and let an administrator move it.

## WM1019

**A native list that isn't sound.** native.json lists the same file (name, os and arch) twice, or the module asks for native.run but names no native list, so nothing it downloads could ever be made runnable.

What to do: List each file once for each os and arch, and name the list in witty.json's native. A module that runs no native code doesn't ask for native.run.

## WM1020

**A player's stream that can't be played.** A player's stream names a route the app's own player plays, so playback goes on when the view closes. It has to be a GET route that says x-witty-auth user or ticket and takes a parameter named item, in its path or its query, so a person or a ticket can ask for it with an item and a Range.

What to do: Name a GET operation with x-witty-auth user or ticket whose item parameter is named item, or take stream out of the player.

## WM1021

**A request body that is too big to take.** x-witty-max-body says how many bytes a route takes in its request body, from 1 to 4294967296 (4 GB). A route that says none takes 1 MB. A body of bytes with no cap says x-witty-body: stream in place of it: the host passes it on as it comes, and the module reads it piece by piece.

What to do: Give a whole number of bytes from 1 to 4294967296, or x-witty-body: stream (and no x-witty-max-body) for a body of bytes with no cap.

## WM1022

**A setup step after nothing.** A setup step says after, the id of the step it comes after, and there is no such step in extends.setup (or it is the step itself).

What to do: Give the id of another entry of extends.setup, or take after out.

## WM1023

**A setting on a page that isn't there.** A settings property says x-witty-page, and the manifest's settingsPages has no page with that id. The server would not know where to draw it.

What to do: Use the id of a page listed in settingsPages, or add the page.

## WM1024

**An address setting that can't be one.** A settings property says x-witty-egress, which lets the module reach the host of the address an administrator saves there. It has to be a string of format uri that the server sets (not x-witty-scope person: a person's setting could point the module anywhere), and the module needs the network capability.

What to do: Make it {"type": "string", "format": "uri", "x-witty-egress": true}, for the server, and ask for network.

## WM1025

**A settings group that isn't a title.** A settings property says x-witty-group, which is the title of the group the server draws the setting in. It has to be a text of 1 to 60 characters.

What to do: Write the group's title, such as "Playback".

## WM1026

**A feature event the module doesn't use.** A subscription to &lt;feature>.&lt;type>, such as tv.tuner.channels-changed, is an event of a shared feature: its provider emits the type its contract lists, and the host delivers it to the modules that use the feature. The module neither lists the feature in uses nor provides it, so the host would never send it.

What to do: Add the feature to uses (and the permission features.use), or take the subscription out. A module that provides the feature may subscribe to its own events.

## WM1030

**A folder setting that isn't one.** A settings property with format folder is a folder an administrator picks for the module, which it reads or writes. It must be a string the server sets, with x-witty-access read or write.

What to do: Make it {"type": "string", "format": "folder", "x-witty-access": "read" or "write"}, without x-witty-scope person, and ask for files.read or files.write.

## WM1031

**A process that waits for a permission it can't wait for.** A process says optIn, the optional permission an administrator has to grant for it to run, and the host never starts it otherwise. The name has to be a permission of the module that says optional, the process has to list it in its own permissions, and it can't run always.

What to do: Name an optional permission of the module, list it in the process's permissions, and take run: always off.

## WM1032

**A route where the server's own pages are.** Under /api/v2/modules/&lt;id>/ the server itself answers files/ (the files witty.json declares), settings/ (the module's settings pages), views/ (the module's views) and storage/ (what its views keep), so a route of the module can't start with any of them.

What to do: Give the route another path.

## WM1033

**A reader that takes books apart without the routes for it.** A reader entry says book: true, so the host asks the module for the book half of the reader bridge, and the module's routes document has to answer it with four operations, each with x-witty-auth host: readerInfo GET /reader/{item}/info, readerPage GET /reader/{item}/pages/{n}, readerChapter GET /reader/{item}/chapter with a query parameter path, and readerSearch GET /reader/{item}/search with a query parameter q.

What to do: Add the operation the message names, with that operationId, method, path and x-witty-auth host, or take book out of the reader.

## WM1034

**Batches that nothing sends.** The scan hook says batch, so the host would send each folder's files to scanIdentifyBatch, but it doesn't set identify, so no file is ever sent to the module.

What to do: Set identify to true, or take batch out. A module that says batch answers scanIdentifyBatch (Module::scan_identify_batch) and needs no scanIdentify.

## WM1035

**Hashes that nothing receives.** The scan hook lists hashes to send in Identify.hashes, but it doesn't set identify, so no file is ever sent to the module and nothing would be hashed.

What to do: Set identify to true, or take hashes out. A hash is one of crc32, md5 and sha1, each at most once.

## WM1036

**A native file that nothing credits.** Every shared library (.dll, .so, .so.N, .dylib) in the package, and every file under bundled/, has to be listed in the files of an entry of bundled in witty.json, so it is credited with its licence. An entry that ends in / lists every file of that folder tree, and the folder has to hold one. A helper's own program under bundled/&lt;os>-&lt;arch>/ is the only exception. An entry also can't list a file that isn't there, or one outside bundled/&lt;os>-&lt;arch>/ of the platform it is listed for.

What to do: Add the file to the files of its entry in bundled, under the platform it is for, or take it out of the module. Correct a path that names nothing.

## WM1037

**A bundled part without its credit.** An entry of bundled has to say the part's name, version, licence (an SPDX expression), source (where its source is) and text (its licence text, a file in the module), so the package's CREDITS.md and credits.json can credit it. A text or offer it names has to be in the module.

What to do: Fill in what is missing, and add the licence text as a file of the module, such as licenses/&lt;name>.txt.

## WM1038

**A GPL part without its source.** A bundled part under a GPL, LGPL or AGPL licence is distributed with the module, so its source must be had: source has to be an https address of the source of this very version, or offer has to name a written offer of the source in the module.

What to do: Set source to an https address with the version in it, such as the release's tarball, or add a written source offer and name it in offer.

## WM1039

**A linked crate without a licence text.** A Rust crate a program of the module links ships no licence file, and its licence isn't one whose standard text the SDK has, so its credit would have no text.

What to do: Add the crate to bundled with its licence text in the module, ask its makers to publish their licence file, or use another crate.

## WM1040

**A helper or user library that can't work.** A helper process (helper: true) needs its program under bundled/&lt;os>-&lt;arch>/ for every platform the module is packed for. Its entry may be a path of folders inside that folder (jre/bin/java), never absolute, never with .. or an empty part. It takes at most 64 args of 1 to 1024 characters each, and only a helper takes args. A settings property that says x-witty-user-library holds the one library file an administrator supplies: it has to be a string the server sets, there can be only one, the module has to ask for native.userLibrary, and a helper has to be there to load it.

What to do: Make the helper's program buildable for that platform (a build entry, or the module's Cargo.toml), or put it under bundled/&lt;os>-&lt;arch>/. Ask for native.userLibrary as optional, add a helper process, and make the setting {"type": "string", "x-witty-user-library": true} without x-witty-scope person.

## WM1041

**A file that can't be in a package.** A file whose path names dvdcss, aacs or bdplus, in any case and anywhere in the path, is never packed. It can't be waived. A library an administrator supplies (native.userLibrary) is outside the package and isn't affected.

What to do: Take the file out of the module.

## WM1042

**A Windows program that needs the Visual C++ runtime.** A .exe or .dll in the package imports the Visual C++ runtime (vcruntime*.dll or msvcp*.dll) and doesn't have that very DLL in its own folder of the package, so it doesn't start on a computer without the Visual C++ Redistributable, and people install nothing. ucrtbase.dll and api-ms-win-crt-*.dll are part of Windows 10 and later, the oldest Windows a server runs on, so they need no copy. witty pack builds Windows programs with the C runtime linked in (-C target-feature=+crt-static); a program built another way, or a bundled third-party DLL, must be too.

What to do: Build it with the C runtime linked statically: for Rust, RUSTFLAGS="-C target-feature=+crt-static" (witty pack does it); for C and C++, /MT. Rebuild a third-party DLL so, bundle the DLLs it names in the same folder, or leave it out.

## WM1043

**files.writeBeside and beside go together.** The capability files.writeBeside lets a module write files beside an item, and only under the names its beside list gives, so a permission for it has to list at least one, and beside is for no other capability. Without a list nothing could be written, and a list on another permission would show people names that mean nothing.

What to do: List the names in the files.writeBeside permission's beside, or take the capability out. Take beside off any other permission.

## WM1044

**A beside pattern that isn't one.** An entry of beside is an exact file name with no separator (cover.jpg), or *. and 1 to 16 letters or digits (*.nfo), and the list has at most 16 entries with none twice, without regard to ASCII case. Anything else, such as *, *.*, a path, .., or a pattern that is wider than a file name, is refused, because a module could then write over what isn't its own.

What to do: Write each entry as *.ext or as one plain file name, and list a name once.

## WM1050

**A library setting that isn't one.** A settings property with format library is a library an administrator picks for the module, which it writes new files into (putLibraryFile). It must be a string the server sets, with x-witty-access write: a module doesn't read a library this way, and a person can't pick one for the server.

What to do: Make it {"type": "string", "format": "library", "x-witty-access": "write"}, without x-witty-scope person, and ask for library.files.write.

## WM1051

**A job that waits too long, or not at all.** A job's after says how long after the module starts it first runs. It is a duration such as 90s, 10m or 2h, from 1ms to 24h: a job that waits longer than a day, or none, is a mistake, since a host that restarts often would never run it.

What to do: Write a duration of at most 24h, such as 15m. For a job that runs when the module starts, say atStart.

## WM1071

**A workflow that brings back the Go tool.** A workflow in .github/workflows sets up Go or runs the wittymodule tool of module API 6. Modules of API 7 are made with the witty CLI alone, and the old tool can't check, pack or sign them.

What to do: Delete the workflow, and run witty workflows --force for ci.yml, release.yml and withdraw.yml, which install only witty.

## WM1072

**A diagnose that can't be answered.** extends.diagnose has the host send POST /v1/diagnose of the module API (Module::diagnose) to the process it names, which reports with patchTask and stops when told task.cancelled. That process needs the capability diagnose among its own permissions, the module subscribes to task.cancelled, and options, when given, is a settings-like JSON Schema: an object with properties.

What to do: Give the process the diagnose permission, subscribe to task.cancelled, and make options {"type": "object", "properties": {...}}, or take options out.

## WM1073

**Diagnose kinds that can't be offered.** extends.diagnose.kinds lists 1 to 32 kinds of folder or file an administrator may pick. A marker is the plain name of a folder or file directly inside a picked folder, such as VIDEO_TS or BDMV: not empty, with no / or \, and not . or ..; an extension is a dot and 1 to 10 lower case letters or digits, such as .iso.

What to do: List 1 to 32 kinds, with plain names as markers and endings such as .iso as extensions.

## WM1074

**Limits for a program it doesn't start.** programLimits says what one run of a program may use, by the program's name as programs lists it. This name isn't there.

What to do: Write the name as programs has it, or take the limits out.

## WM1075

**A test setup that can't be.** x-witty-test-setup names the operation witty test calls before this one, for a route that has nothing to give until then. witty test first expects one of the 4xx answers the route lists, then calls the setup with its example, then expects the good answer.

What to do: Name another operation that changes something (not a GET) by its operationId, and list the 4xx this route answers before.

## WM1076

**Kinds for an event that has none.** A subscription's kinds let through only events about items (or a library) of those kinds. This event says no kind, so with kinds none of them would ever come.

What to do: Take kinds out, or subscribe to library.items.changed, library.item.added, library.item.changed, library.item.removed or library.removed.

## WM1077

**Labels that don't fit a setting.** x-witty-enum-labels is what people read for each value of a setting's enum, in place of the value itself. Each value needs one, and nothing else may have one.

What to do: Write {"enum": ["single", "double"], "x-witty-enum-labels": {"single": "One page", "double": "Two pages"}}.

## WM1078

**A route limit that can't be kept.** A route may say x-witty-timeout (such as 45s or 10m), x-witty-max-answer (such as 4MB), x-witty-csp: sandboxed-page (a ticket route only) and x-witty-confirm: true (a route for a person or an administrator only, which the server asks the person's password for).

What to do: Write a time such as 45s, a size such as 4MB, or take the line out.

## WM1079

**A setup step that saves nothing there.** extends.setup[].saves names properties of the module's settings schema, the only things the step may change.

What to do: Name a property of the settings, or take it out of saves.

## WM1080

**A hidden section with nothing in its place.** A settings page with hidden: true takes the server's own section with that id out of the menu, so it has to say in launch which page of the module opens instead.

What to do: Add launch, or take hidden out.

## WM1081

**A description that is too long.** The Markdown file description names is what a store shows about a module, and what a release changes and what stays with it go there too. It may have at most 8000 characters.

What to do: Shorten it, and link to the rest.

## WM1082

**An unfinished version.** status says experimental or incomplete. A server says so and installs it only when an administrator agrees. This is a note, and never fails a check.

What to do: Set status to stable or beta when the version is finished.

## WM1083

**The release line isn't as it should be.** A testing or nightly build has a date for a version, so it says in line which release it leads to: ranges are checked against that. A numbered version says it itself, and never has a line.

What to do: Leave line out of the module's own witty.json, and give version a number. witty pack --channel testing writes a date and its line into the package.

## WM1084

**Not a version.** A version is 1.2.3, or 1.2.3-alpha, 1.2.3-alpha.2, 1.2.3-beta or 1.2.3-beta.2 for one before it. A testing or nightly build has a real date and its number that day, such as 2026.12.22-testing.1. No other suffix is known, and no number starts with a zero.

What to do: Give the module a numbered version. witty pack --channel writes a date into the package.

## WM1085

**Data from a later format.** data.migratesFrom is the oldest format this version can bring up to data.format, so it can't be a later one.

What to do: Set it to data.format or lower, or leave it out when every earlier format can be brought up.

## WM1086

**A picture a store can't show.** The icon or a screenshot isn't a picture a store takes: an SVG or PNG icon of at most 1 MB, and PNG, JPEG or WebP screenshots of at most 4 MB each, all of 1 to 8192 pixels a side. An SVG needs a width and height, or a viewBox.

What to do: Save the picture again in one of those forms, or smaller.

## WM1090

**A player that plays nothing.** An extends.players entry has no view, no stream and not open, so nothing would happen when a person plays an item; or it has both stream and open, which are two answers to one question.

What to do: Give the entry a view, a stream (a GET route with item), or open: true, for which the module answers playOpen.

## WM1091

**A setting that can't hold a view's picture host.** views.&lt;name>.imageSettings names the settings whose address the view may load pictures from. Each must be in settings.json as a string of format uri or address-template that the server sets and that isn't secret, and its default, if it has one, an https address of a host on the internet. Another would let a person, or an address in the home network, into the view's content rules.

What to do: Make the setting {"type": "string", "format": "uri"} for the server, with an https default or an empty one, or take it out of imageSettings.

## WM1092

**A container image that can change unseen.** The permission containers lists an image with no tag, or with latest. The administrator agrees to what is listed, and such a name stands for another image tomorrow.

What to do: Name a tag that says the version, such as :1.4.2, or the image's digest (@sha256:...).

## WM1093

**An address template that isn't one.** A settings property with format address-template holds the address of a map's tiles or the like: https://, a host name on the internet, and {z}, {x} and {y} once each after it. The first part of the host may be a list, {s:a,b,c}, of 1 to 8 names to spread the calls over. It is a string the server sets, for an administrator chooses the host.

What to do: Make it {"type": "string", "format": "address-template"} without x-witty-scope person, with an empty default or one such as https://{s:a,b,c}.tiles.example.org/{z}/{x}/{y}.png.

## WM1094

**A command and its route don't agree on the password.** A page command says reauth and the route it calls doesn't say x-witty-confirm, so the route would run without the password for anyone who asks it by itself; or the route says so and the command doesn't, so the app wouldn't ask and the route would refuse.

What to do: Give the command "reauth": true and its route "x-witty-confirm": true, or neither.

## WM1095

**Unknown parental switch.** A parental in witty.json or the screens file, or an x-witty-parental on a route, names no switch of declares.parental. Nobody could turn it off, so a host treats it as off for everyone and the part is never shown.

What to do: Use the id of a switch in declares.parental, add the switch there, or take the field out.

## WM1096

**A switch that guards nothing.** declares.parental has a switch that no parental or x-witty-parental names, so a host hides and refuses nothing when it is off. Only the module's own checks, if it has any, act on it.

What to do: Put parental on what the switch is for, or take the switch out. A switch the module only checks itself may stay.

## WM1097

**Guarded in one place, open in another.** A source, command or route is used only by parts a parental switch guards, and isn't guarded itself. It can still be asked for by itself while the switch is off.

What to do: Give the source or command parental, or the route x-witty-parental, with the same switch.

## WM1098

**An app the module doesn't list.** A launch action in a screens file opens a package that launches doesn't list, so a host takes it out and nobody sees it.

What to do: List the package in launches, with why the module opens it.

## WM1099

**Unknown kind.** The kinds of an entry of players, readers, menus or actions name neither a library or media kind of the server's nor one the module declares, so who it is for can't be told.

What to do: Use one of the server's kinds, such as games or movie, or declare it in declares.libraryKinds or declares.mediaKinds.

## WM1100

**A room that can't be started.** rooms.&lt;name> in witty.json is a program the host starts in a closed room. The native.json of the module lists no program by the name it gives, or the module asks for rooms.run and lists no rooms, so nothing could ever be started.

What to do: Name a file of native.json whose kind is program, or a program of the package, and take rooms.run out when there are no rooms.

## WM2001

**Not signed in to the host.** A call came without a token this host made, or with one that has run out or was taken back. Nothing is answered without one.

What to do: Use the SDK's host client, which carries and renews the token.

## WM2002

**Capability not asked for.** The manifest uses something that needs a capability the module doesn't ask for. The host would refuse it.

What to do: Add the capability to permissions, with the reason an administrator will read.

## WM2003

**Capability not granted.** The call needs a capability this process doesn't have: the manifest doesn't ask for it, the process leaves it out, or an administrator refused it.

What to do: Ask for it in witty.json, or check GET /v1/grants and do without.

## WM2004

**Process asks for more than the module.** A process lists a capability that isn't in the module's permissions, so no administrator was asked for it.

What to do: Add it to the module's permissions, or take it off the process.

## WM2005

**Capability asked for twice.** The same capability is in permissions more than once, so it isn't clear which reason and limits count.

What to do: Keep one entry for each capability.

## WM2006

**Nobody is signed in.** The route is for people with an account, and the request came from nobody.

What to do: Sign in. A route that must work without an account, such as a file a player fetches, uses a ticket.

## WM2007

**Not for this account.** The route's x-witty-auth asks for more than this person has.

What to do: Use an administrator's account, or change who the route is for.

## WM2008

**Ports without the home network.** A network permission lists ports, but it only reaches the listed hosts. Ports to bind belong to a module that reaches the home network: network.listen.lan, or network with any.

What to do: Put the ports on a network.listen.lan permission, or ask for network with any.

## WM2009

**This address doesn't open that socket.** A view connected to a socket with an address that has run out (it works for a minute), was changed, was made for another route, module or person, or isn't one the host made.

What to do: Ask the bridge for a new address with socket(), and connect at once.

## WM2010

**Not a name the module may write.** writeBeside and deleteBeside take a file name that matches one of the patterns in the beside list of the module's files.writeBeside permission: an exact name, or *. and an extension, matched without regard to ASCII case. This name matches none, so the module may not write it or delete it.

What to do: Write a name the list allows, or list the name in the permission's beside in witty.json (the administrator sees the list at install).

## WM2011

**That password isn't right.** A route that says x-witty-confirm asks for the person's password with the request, and the one given is wrong. The module isn't called.

What to do: Give the password of the account that is signed in.

## WM2012

**Turned off for this profile.** A parental switch of the module's (declares.parental) is off for the person, and the route or socket is one the switch guards (x-witty-parental). The module isn't asked.

What to do: Turn the switch on in the profile's limits, or don't offer the person what calls this: everything guarded is already left out of the lists.

## WM2013

**Too many tries.** The password that confirms something was wrong too often. Each further try has to wait longer, and until then a right one is refused too. The module isn't called.

What to do: Wait for as long as Retry-After says.

## WM3000

**It failed without saying why.** The other side answered with an error that isn't a problem document.

What to do: Answer errors with the SDK's Problem, which has a code and says what to do.

## WM3001

**Nothing answers this.** The operation, job, source, event or feature call has no handler.

What to do: Add a handler to the Module in main.rs, with the same name as in witty.json.

## WM3002

**The request doesn't match the contract.** A parameter or the body isn't what the API document says.

What to do: Compare the call with the document: witty schema host-api

## WM3003

**The body is too large.** JSON bodies are at most 8 MB, so one call can't fill the memory.

What to do: Page a long list, and send files as streams.

## WM3004

**Something went wrong inside.** The handler panicked, or its answer couldn't be written.

What to do: Read the module's log.

## WM3005

**No answer.** The other side isn't running, or took too long.

What to do: Read the log for a crash. Do long work in a job.

## WM3006

**The answer doesn't match the contract.** The answer isn't what the API document says, so it couldn't be read.

What to do: Return the type the document names.

## WM3007

**No such operation.** The address or method isn't in the API document.

What to do: Check the path and method, or add the operation to the document.

## WM3010

**Bad API document.** A routes document isn't an OpenAPI 3.1 document, or a feature's contract isn't in the form of schemas/7/feature.json (witty schema feature), so no client can be made from it.

What to do: Correct what the message names. The routes of a module made with witty new show the form.

## WM3011

**Route without access rules.** Every route says who may call it, in x-witty-auth. Without it the host wouldn't know whom to let in.

What to do: Add "x-witty-auth": "user", "admin", "ticket" or "host" to the operation.

## WM3012

**Unknown event.** The module subscribes to an event the host doesn't send, or keeps data about people without hearing when one is deleted.

What to do: Use an event from the Host API's webhooks (witty schema host-api), or &lt;module>.&lt;event> for another module's.

## WM4004

**Only for administrators.** listPlaces and listFolder show the server's own folders, and getStatsHistory and getStatsDrives show the whole machine, so they are only answered for a call made on behalf of an administrator. A person who isn't one, or a job or event that acts for nobody, is refused with 403.

What to do: Make the call from a route marked x-witty-auth admin, so it carries an administrator's token.

## WM4005

**A network path.** listFolder lists folders of the computer the server runs on. A path that starts with two slashes or backslashes, or with \\?\UNC\, is on the network, and the server doesn't reach out to those.

What to do: Mount the share on the server's computer and give the path it has there.

## WM4006

**Not a folder.** listFolder lists a folder, and the path names something else, such as a file.

What to do: List the folder that holds it: the path without its last name.

## WM4007

**Statistics aren't for this call.** The statistics calls (stats.read) answer for a person, and only one the server's owner lets see statistics (the setting statsViewers: administrators, adults or everyone; administrators always may). A call that acts for nobody, such as a job or an event, or for a person who may not, is refused with 403.

What to do: Call it from a route a person called, and ask the owner to let that person see statistics.

## WM4008

**The item has no motion clip.** A view asked the bridge's image for kind motion, the short video of a live photo, and the item has none. The host answers with this instead of an address that would fail when the view used it.

What to do: Ask only for items that have a clip (a live photo's item says so), and show the still picture when the answer is this error.

## WM4009

**The module doesn't hold it.** A module changes, fills, empties and removes only the libraries it made with createLibrary, and the items in them. A library or item of the server's own, or of another module, is refused with 403. A module may also set and remove the pictures of the items its scan hook identified.

What to do: Make the library with createLibrary and change that one.

## WM4010

**A path leaves its folder.** A path that is meant to be inside a folder, such as an item's file, a slate in the data folder or a file to write there, has a leading slash, a drive, a backslash or .. in it.

What to do: Use a relative path with / between names, such as BDMV/PLAYLIST/00001.mpls.

## WM4011

**The host won't take in that stream.** transcode takes a network stream only from an http or https address the module may reach: a host its network permission lists, or any host if it asks for that. localhost and addresses on this network need network.listen.lan or network for any host. An address with a name and password in it is refused.

What to do: List the stream's host in the network permission, or ask for network.listen.lan.

## WM4012

**Screen time is used up.** startSession is refused because the person has no screen time left today.

What to do: Tell the person, and let them ask an administrator for more time.

## WM4013

**That kind of play is off.** startSession is refused because the person's profile has this kind (game, video, music or read) turned off.

What to do: Don't offer that kind to this person.

## WM4014

**The person is signed out.** startSession is refused because the person is signed out, so nobody is playing for them.

What to do: Start the session when the person is signed in again.

## WM4015

**Not a reader view.** A view called one of the bridge's reader.* calls, and it isn't a reader view for a book: its manifest doesn't name it in extends.readers, or the host opened it without an item. The reader calls are only for a view the host opened for a book, and only about that book.

What to do: Name the view in extends.readers with the formats it reads, and open it through the app's own Open for a book.

## WM4016

**Not for this kind of book.** A reader view asked for something its book's format doesn't have: a page picture of an EPUB, a chapter of a comic, or the file of a book the host serves as pages.

What to do: Ask reader.info what the book has, or look at the format in the view's hello params.

## WM4019

**Not a book this reader reads.** A reader view was opened for an item that isn't a book, or whose format the reader's entry in extends.readers doesn't list, so the host has nothing for it to read.

What to do: List the format in extends.readers[].formats, or open the item with a reader that claims it.

## WM4020

**That folder can't be written to.** A setting with format folder and x-witty-access write is a folder the module writes to, and the server refuses to save one that is a system folder (such as /, /etc, /usr, C:\Windows or C:\Program Files), the server's own folder (where it keeps the module's data, or the module's package), a library's folder, or one with any of those inside it. An empty value means the module's data folder, and is fine. Saving the settings (putSettings, or an administrator) is refused with 400 and nothing changes.

What to do: Pick a folder of its own, away from the system, the server and the libraries.

## WM4021

**The module's storage is full.** witty.storage keeps at most 1 MiB for each person and module, shared by all the module's views and synchronised between the person's devices, counting every key and value written out as JSON, and at most 64 KiB a value. A set that would go over is refused and changes nothing. A key is 1 to 128 characters.

What to do: Remove what the module's views no longer need with storage.remove, or keep less.

## WM4022

**Too many wakes.** A module may have at most 64 wakes (putWake) at once. A call that would make a 65th is refused with 409 and changes nothing. Putting a key that is already there moves that wake and is fine.

What to do: Remove a wake with deleteWake, or give an existing key a new time.

## WM4023

**Too many activities.** A module may show at most 16 activities (putActivity) on the host's Tasks page at once. A call that would make a 17th is refused with 409 and changes nothing. Putting a key that is already there changes that activity and is fine.

What to do: Remove an activity that is over with deleteActivity, or show one line for several things.

## WM4024

**Library not installed.** findLibrary: the module lists the library in its libraries permission, but the host found no installed copy in the system's library locations.

What to do: Install the library on the server's computer, or let the module do without it.

## WM4025

**An administrator's picture stays.** An administrator set this picture of the item by hand, and a picture set by hand wins over a module's. putItemPicture and deleteItemPicture for it are refused with 409, and nothing changes.

What to do: Leave the picture alone, or ask the administrator to remove theirs.

## WM4030

**Not in the module's native list.** The module asked to make a file runnable (verifyNative), and its signed native.json has no entry with that name for this computer's os and arch. Only what the signed package lists can ever be run.

What to do: Add the file to native.json before the package is signed, for each os and arch it is for.

## WM4031

**The file isn't what native.json says.** The file's size or SHA-256 differs from its entry in native.json, so it isn't the file the publisher signed for. Nothing was deleted, and the file stays in the data folder, unrunnable.

What to do: Download the file again from where the publisher put it, and check that native.json has its current hash.

## WM4032

**Not a file of the data folder.** verifyNative takes the path of a file inside the module's data folder, with forward slashes. This one is empty, absolute, leaves the folder (..), is a link, or isn't a file that exists.

What to do: Download into the data folder (WITTY_DATA), and pass the path from there.

## WM4033

**Too many tasks.** A module may have at most 16 tasks open (running) on the host's Tasks page at once (createTask). A call that would make a 17th is refused with 429 and changes nothing. A task that has ended with done or failed no longer counts.

What to do: End a task with patchTask (state done or failed) first, or show one task for several things.

## WM4034

**Not a plain file name.** A file beside an item is named by a plain file name: not empty, not . or .., at most 255 bytes, with no /, \ or : and no control character. The name in the request is another thing, such as a path.

What to do: Give the file's name alone. A module writes beside an item, never in another folder.

## WM4035

**Not a file the module wrote.** A module may overwrite or delete only a file it wrote itself with writeBeside, which the host records. A file of that name is already there and the module didn't write it (a person's own file, or one another program made), or is no longer a plain file, so it stays as it is.

What to do: Pick another name, or let the person move their file away.

## WM4043

**The file is there already.** putLibraryFile never replaces a file: the path names a file or folder that is there, or has a file where a folder would go. Nothing was written.

What to do: Write the file under another name, or take the old one away first with deleteLibraryFile, which only takes away files this module wrote.

## WM4044

**The library takes no files.** putLibraryFile writes into the folder of a library, and this one is read-only or has no folder: a held library has one only when it was made with folder: true. Nothing was written.

What to do: Make the library with createLibrary and folder: true, or ask the administrator for a library that isn't read-only.

## WM4045

**No room for the file.** The disk the library's folder is on has no room for the file. It is answered with 507, and what was written is taken away.

What to do: Free some space, or write to a library on another disk.

## WM4046

**The file is over the module's limit.** The Content-Length of a putLibraryFile is more than libraryFiles.maxBytes of the manifest, which is 4 GiB when it says nothing and at most 64 GiB. It is refused before a byte of the body is read.

What to do: Raise libraryFiles.maxBytes in witty.json, up to 64 GiB, or write a smaller file.

## WM4047

**A file with no length.** putLibraryFile needs Content-Length, so the host can say no to a file that is too big or won't fit before it takes any of it. A body sent in chunks, with no length, is refused with 411.

What to do: Send the file's size in Content-Length. The SDK's client does.

## WM4048

**The module may not write there.** putLibraryFile writes only into a library the module holds (one it made with createLibrary) or one an administrator picked for it in a setting of format library with x-witty-access write. This library is neither.

What to do: Write to a library of the module's own, or ask the administrator to pick this one in the module's settings.

## WM4050

**A reaction needs a person.** putItemReaction sets the reaction of the person the call acts for, and the reaction filter of listItems reads it, so a call that acts for nobody (a job or an event) can't use them. It is refused with 400 and changes nothing.

What to do: Call it from a route a person called, with their token. A job that must react for someone can't: keep that in the module's own store.

## WM4051

**A reaction is -1, 0 or 1.** A reaction is 1 (likes the item), -1 (dislikes it) or 0 (none, which takes it away). The reaction filter of listItems is 1 or -1. Another value is refused with 400 and changes nothing.

What to do: Send -1, 0 or 1, and ask for 1 or -1 when filtering.

## WM4052

**No such facet.** listFacets counts items by a facet, and the where of listItems filters by one: genre, studio, network, certificate, year, decade, kind, library, tag, or a module's own field as &lt;module>.&lt;name>. Another name is refused with 400.

What to do: Use one of those names. A field of an item needs its module's id in front, such as wittyplay.console.

## WM4053

**It is busy.** The module can't do it now because it is doing something else. retryAfter, and the header Retry-After, say after how many seconds it is worth trying again. Nothing is wrong: a host tells the person to wait, runs a job again after that time, and keeps an event for it.

What to do: Try again after the time it says.

## WM4054

**It is turned off.** The part of the module that was asked is turned off, in its settings or for this person.

What to do: Turn it on in the module's settings, or leave it out of the page.

## WM4055

**It isn't set up.** The module needs something from an administrator first, such as an address, a key or a folder.

What to do: Finish the module's setup in its settings.

## WM4056

**Something it needs isn't there.** The module needs something this computer or this server doesn't have, such as a program, a container engine or a device; the detail names it. The host never installs it by itself.

What to do: Install or connect what the detail names, and try again.

## WM4057

**Pictures can't come from there.** A setting that says where a view loads pictures from (views.&lt;name>.imageSettings) takes only an https address of a host on the internet, by its name: no other scheme, no user name, no address in numbers, and no name that is or leads to the home network or the server itself.

What to do: Give the https address of a host on the internet.

## WM4058

**There is nothing the player can play.** The module answered playOpen with something the app's own player can't be given: a stream or picture that isn't a GET route of the module's with x-witty-auth ticket, a title that is missing or too long, or a next or previous that names neither or both of item and key.

What to do: Answer with a route of the routes document, and with exactly one of item and key in next and previous.

## WM4059

**The module wrote no such file.** An entry given to putLibraryItems names a file that this module didn't write into that library with putLibraryFile, or that it has taken away since.

What to do: Write the file with putLibraryFile first, and name it by the same path.

## WM4060

**A diagnose went quiet.** The host made a task for a diagnose (extends.diagnose), and the module said nothing of it with patchTask for 60 seconds, or didn't end it within 10 seconds of task.cancelled. The host failed the task, and a later patch of it is refused with 409.

What to do: Report progress with patchTask (Cx::task_progress) at least every minute, and stop and patch {state: cancelled} within 10 seconds of task.cancelled. The witty runtime does the second by itself.

## WM4061

**This host doesn't offer that.** The host can't do this part of a transcode: mixing in a second sound (secondAudio), showing a second picture (secondVideo) or mapping high dynamic range (hdr). It says so, and never leaves the part out in silence.

What to do: Ask again without that part, and tell the person what is missing.

## WM4062

**It needs your password.** The route says x-witty-confirm, or the page command says reauth, so it runs only when the person has just given their password, and the request came without one. The module wasn't called. A host that has no passwords, such as an app on its own, always answers this.

What to do: In an app: ask the person for their password, and send the request again with it. A view does nothing: the app asks.

## WM4063

**The route's bytes can't be read in ranges.** The media of a transcode comes from a route of the module (media with route), which the host reads with Range. The route has to answer 206 with the exact Content-Range asked for, and every time with the same length and the same strong ETag. It answered something else, a redirect included, or changed while the session ran, which ended it with the reason source.

What to do: Answer each Range request with 206, Content-Range and an ETag that changes only with the bytes.

## WM4064

**The module didn't declare that kind.** updateItem gave an item a kind that extends.scan.itemKinds of the manifest doesn't list.

What to do: List the kinds the module gives items in extends.scan.itemKinds.

## WM4065

**An administrator chose the kind.** updateItem gave another kind to an item whose kind an administrator set by hand. That one stays.

What to do: Leave the item as it is.

## WM4066

**This system can't close a room.** startRoom starts a program only in a closed room, and this system lacks something a room needs, or can't give it what the start asks for, such as shared memory of its own. The detail says what. Nothing was started, and no setting starts it without.

What to do: Do without what the detail names, or run the server on a system that has it.

## WM4067

**A room can't have that file.** startRoom named a file or folder the module may not reach itself, one that isn't there, one that is a link or lies behind one, or a native file whose bytes aren't those native.json lists.

What to do: Name a file in the module's data or package, a file of an item it may read, or a native file verifyNative accepted, by its own path and not a link's.

## WM4068

**More than the manifest says.** startRoom asked for more memory, more time or something else than rooms.&lt;name> of witty.json lists, or as many of these rooms run already as atOnce says.

What to do: Ask for no more than the manifest says, or stop a room first.

## WM4069

**An administrator chose the rating.** updateItem gave a rating to an item whose rating an administrator set by hand. That one stays.

What to do: Leave the item as it is.

## WM5001

**The process didn't start.** The program ended, or didn't answer that it was ready, before its time was up.

What to do: Read the module's log, where what it printed is kept. Raise startTimeout if it needs longer.

## WM5002

**The process stopped by itself.** The program ended while the host wanted it running. The host starts it again after a pause that grows each time.

What to do: Read the module's log for what it printed last.

## WM5003

**Turned off after crashing.** The process crashed five times in ten minutes, so the host stopped starting it.

What to do: Fix the crash, then turn the module on again.

## WM5004

**The module is off.** Someone turned the module off, or it is being stopped, so nothing in it runs.

What to do: Turn the module on.

## WM5005

**Over its memory budget.** The process, with everything it started, held more memory than witty.json says it needs. The host ended it, so the rest of the computer keeps working.

What to do: Stream large files in place of reading them whole, and bound every cache. witty test shows what the module uses. Raise limits.memory only for what it truly needs.

## WM5006

**Over its CPU budget.** The process used more than its share of a core for a minute. The host lets it go on, with only what nothing else wants.

What to do: Do long work in a job, and less of it at once. Raise limits.cpu only for what it truly needs.

## WM5007

**Too many open sockets.** The module already has as many WebSockets open as a host allows (64), so another can't be opened.

What to do: Close the sockets a view no longer uses, and open one socket for many things in place of one for each.

## WM5008

**A socket message is too large.** A message over a socket was more than 1 MB. The host closed the socket (code 1009) and says this code in the reason.

What to do: Send large things in pieces, or by an address the view fetches, not in one message.

## WM5009

**A socket went quiet.** Nothing came over the socket for 30 seconds, not even an answer to the host's pings, so the host closed it (code 1001).

What to do: A view in a browser answers pings by itself. Check that the connection to the person is still there, and open the socket again.

## WM5010

**WittyHost couldn't start.** The host that runs the module on this computer couldn't open its folder or its sockets.

What to do: Read the message for what it couldn't open. witty doctor checks this computer.

## WM5011

**A request body is more than the route takes.** A route says how much it takes in a request body: x-witty-max-body, in bytes, at most 4 GB, and 1 MB when it says none. The request said it is longer, or it sent more than that, so the host stopped it before the module read it all.

What to do: Send less, or in pieces. A module that needs bigger bodies raises x-witty-max-body on the route.

## WM5012

**A program is over its memory budget.** A run of a program the module starts, with everything it started, held more memory than its programLimits in witty.json allow. The host ended that run alone: the process that started it goes on, and sees the program end.

What to do: Raise the program's memory in programLimits with a reason, or start it with less to do. The process that started it should say what happened, and offer to try again.

## WM5013

**A route took longer than it may.** The route says x-witty-timeout, and the module didn't answer, or didn't finish its answer, within it.

What to do: Do long work in a job and answer at once, or raise x-witty-timeout on the route.

## WM5014

**A route answered more than it may.** The route says x-witty-max-answer, and the answer is larger.

What to do: Page the answer, or raise x-witty-max-answer on the route.

## WM5015

**The screens file is too large.** A module's screens file (ui.documents in witty.json) is at most 1 MB. WittyHost doesn't start a module with a larger one, as a server doesn't install it.

What to do: Take out what is written twice: use a component of the module's own for a section many pages have, and keep pictures and long texts in files of their own.

## WM6001

**The build failed.** A process of the module couldn't be built, so there is nothing to run.

What to do: Read the compiler's message above.

## WM6002

**No way to build it.** The module has a process, and neither a build entry for it nor a Cargo.toml to build it from.

What to do: Add the process to build in witty.json, with kind rust or command.

## WM6003

**Can't build for that platform here.** This computer has no toolchain for the platform asked for.

What to do: Install the target with rustup, and a linker for it, or build there: the witty GitHub Action builds each platform on its own machine.

## WM6004

**The folder isn't empty.** A new module is only made in a new or empty folder, so nothing of yours is overwritten.

What to do: Choose another folder.

## WM6005

**The package isn't sound.** A file in the package doesn't match its digest, isn't listed, or has a name that can't be used, so the package was changed or badly made.

What to do: Make the package again with witty pack, or get it again from its publisher.

## WM6006

**The signature isn't good.** The package, the list of withdrawn versions or the catalogue isn't signed, or its signature doesn't match its bytes, or it isn't signed with the key it must be signed with.

What to do: Sign a package with witty sign, a list with witty withdraw or witty restore, and a catalogue with witty catalog sign. Check with the publisher that the key is theirs.

## WM6007

**The key can't be read.** The file isn't an Ed25519 private key as witty keygen makes it.

What to do: Make a key with: witty keygen

## WM6008

**The file can't be read or written.** The computer refused to read or write a file the tool needs.

What to do: Check that the file is there, that you may change it, and that the disk isn't full.

## WM6009

**A heavy dependency.** The module builds in something that takes much memory, disk or time to start. On a small computer that slows down everything else.

What to do: Use what the fix names, or ask the host for it: it makes HTTP requests, keeps data and shows pages for modules already.

## WM6010

**Not for this server.** The package needs another module API or server version, or has no program for this computer.

What to do: Get the package for this platform, or update the server.

## WM6011

**Not newer than what is installed.** The same version with other contents is already installed, or the channel the module follows already gave a newer one. On one channel a module only goes forward.

What to do: Install a newer version, or choose another channel. While making a module, raise its version, or use witty dev.

## WM6012

**Withdrawn for security.** The module's publisher withdrew this version for security, in the signed list of withdrawn versions, so it isn't installed, and a host stops using it where it is.

What to do: Install a newer version. The reason is in the list.

## WM6013

**The list of withdrawn versions isn't sound.** The list isn't what schemas/7/withdrawals.json says, is another module's, is a format this tool doesn't read, or an entry to add isn't right: a version that isn't one, or a reason that is empty, longer than 500 characters or on more lines than one.

What to do: Change the list only with witty withdraw and witty restore, which write it as it must be, and sign it again.

## WM6014

**The catalogue isn't sound.** The catalogue isn't what schemas/7/catalog.json says, is larger than 8 MB, isn't sorted (modules by id, and versions by kind, newest first), lists something twice, or has an entry whose channel or line isn't its version's, so a server can't trust what it offers.

What to do: Make it with witty catalog add, which keeps it sorted, and look for what is wrong with witty catalog check.

## WM6015

**The catalogue is newer than this reads.** The catalogue's format is newer than the one this server or tool reads, so it can't know what the fields mean. Nothing of it is used.

What to do: Update the server or the SDK.

## WM6016

**The version wasn't raised.** The module's files changed since the tag of its version, and witty.json still says that version. A tag never moves, because people have installed from it, so what changed could never reach anyone.

What to do: Raise it with witty bump, and release that.

## WM6017

**The version can't be changed.** The version couldn't be raised: it isn't one, it isn't newer than the current one (a published version never comes back), it is past the upper bound a consumer allows, or a file that must say it can't be changed.

What to do: Give a version that is newer, such as patch, minor, major or 0.5.0. A consumer whose range ends below it is changed by hand.

## WM6018

**git can't tell.** The folder isn't in a git repository, or the git program isn't there, so what changed since the last release can't be found.

What to do: Install git, and run this in the module's repository, with its tags fetched (in CI, fetch-depth: 0).

## WM6019

**Not on the list.** The version isn't in the list of withdrawn versions, so there is nothing to restore.

What to do: Look at the list: it is the file withdrawals.json, beside the module.

## WM6020

**Can't list that package.** The package can't be added to the catalogue: it is signed with another key than the module's publisher, its manifest lacks the summary or the repository a catalogue entry needs, it has programs for no platform or for several, its icon or a screenshot isn't a picture a store shows, or it would share a version with a package for every platform and one for a single platform.

What to do: Sign with the module's own key. Give witty.json a summary and a repo. Add one package for each platform, each as witty pack made it.

## WM6021

**Not for that server.** The server range in witty.json doesn't include the server version that was asked about, so that server would refuse to install the module.

What to do: Widen server in witty.json, or release a version of the module that runs on that server.

## WM6022

**The package would be too large.** A host installs a package of at most 20,000 files and 4 GB opened up, so a larger one would be refused wherever it went.

What to do: Leave out what the module doesn't need on that platform: files under bundled/ for other systems, debug symbols, test data.

## WM6023

**It can't open the data.** The module's data was kept by a later build than this one, or it is older than this one can bring up to date. Installing it could lose what people have saved.

What to do: Stay on the version there is. The change of channel can be made once the channel has a build that opens the data.

## WM6024

**Not on that channel.** The package is on another channel than the module follows, and that channel doesn't offer it. Nightly and testing have only their own builds. Alpha, beta and stable have theirs and what is steadier.

What to do: Choose the package's channel for the module, or get a package of the channel it follows.

## WM6025

**No version for that build.** A testing or nightly package gets a date for a version, and the line of the release it leads to, which is taken from the number in the module's witty.json. One of these can't be: the channel isn't testing or nightly, the day isn't one, the builds of a day are counted from 1, or witty.json has no numbered version.

What to do: Give the module a numbered version such as 0.5.0-alpha, and pack with --channel testing or nightly, a day such as 2026-12-22 and a build from 1.

## WM6030

**Built for size, not speed.** The module's release profile sets opt-level "s" or "z", which makes a smaller program that runs slower. A small computer needs it fast more than small.

What to do: Take opt-level out of [profile.release], or set it to 3. Keep lto = true and codegen-units = 1.

## WM6031

**It says who built it.** A file of the package holds the path of your home folder, which has the name of your account in it. Everyone who gets the package could read it.

What to do: Programs that witty builds with cargo have such folders taken out. For a program of a build command, a bundled file or a page's source map, tell its own tool to leave them out: --remap-path-prefix for Rust, -ffile-prefix-map for C and C++, no source maps for pages.

## WM7001

**View reaches outside its package.** The view's page loads a script, style or frame from another address, or by a path that starts with /. Views run with a policy that blocks other addresses, and the app opens a view at a signed address of its own files, where a path from / leads nowhere, so that part would be missing.

What to do: Put the file in the view's folder and refer to it with a relative path (witty.js, not /witty.js).

## WM7002

**Nothing to show on some TVs.** The view is a web page, and Apple TV can't show one. People there would find an entry that opens nothing.

What to do: Name an SDUI page in fallback. If the view is of no use on a TV, set fallback to false, and the apps there leave it out.

## WM8001

**A conformance test failed.** The module doesn't do something every host counts on.

What to do: Read what the test found. Each is described in the SDK's documentation.

## WM8002

**Over the low-end profile.** With nothing to do, a process uses more than next to nothing (an error), or while it works the module uses more than a small computer can spare (a warning, never a failure: a feature that needs more keeps it).

What to do: Idle: stop timers and threads that run for nothing, and start on demand. Busy: stream in place of reading whole files, bound caches and use few threads, or declare what the feature needs.
