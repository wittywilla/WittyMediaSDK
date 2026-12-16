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

**Unknown process.** A job, scan hook, feature or migration names a process that isn't in processes.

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

What to do: Give it every, at, atStart or byHand.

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

**Bad API document.** A routes document or a feature's contract isn't an OpenAPI 3.1 document the tools can read, so no client can be made from it.

What to do: Correct what the message names. The routes of a module made with witty new show the form.

## WM3011

**Route without access rules.** Every route says who may call it, in x-witty-auth. Without it the host wouldn't know whom to let in.

What to do: Add "x-witty-auth": "user", "admin" or "ticket" to the operation.

## WM3012

**Unknown event.** The module subscribes to an event the host doesn't send, or keeps data about people without hearing when one is deleted.

What to do: Use an event from the Host API's webhooks (witty schema host-api), or &lt;module>.&lt;event> for another module's.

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

## WM5010

**WittyHost couldn't start.** The host that runs the module on this computer couldn't open its folder or its sockets.

What to do: Read the message for what it couldn't open. witty doctor checks this computer.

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

**The signature isn't good.** The package isn't signed, or not with the key it must be signed with.

What to do: Sign it with witty sign. Check with the publisher that the key is theirs.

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

**Not newer than what is installed.** The same version with other contents, or a newer version, is already installed. A module only goes forward, because its data may not fit older code.

What to do: Install a newer version. While making a module, raise its version, or use witty dev.

## WM7001

**View reaches outside its package.** The view's page loads a script, style or frame from another address. Views run with a policy that blocks it, so that part would be missing.

What to do: Put the file in the view's folder and refer to it with a relative path.

## WM7002

**Nothing to show on some TVs.** The view is a web page, and Apple TV can't show one. People there would find an entry that opens nothing.

What to do: Name an SDUI page in fallback. If the view is of no use on a TV, set fallback to false, and the apps there leave it out.

## WM8001

**A conformance test failed.** The module doesn't do something every host counts on.

What to do: Read what the test found. Each is described in the SDK's documentation.

## WM8002

**Over the low-end profile.** The module uses more than a small computer can spare, so it would slow down everything else on one.

What to do: Start on demand, stream in place of reading whole files, bound caches, and use few threads.
