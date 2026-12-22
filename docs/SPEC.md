# The WittyMediaServer module specification

**Module API 7.** This is the contract a module is held to. The exact fields and calls are in the
schemas (`schemas/7`) and in the pages made from them, under [reference](reference/manifest.md). This
page says how the parts fit, and the rules a schema can't say.

Where this page and the code disagree, the code is right. A server decides what it installs, runs and
allows: a module, a catalogue or a store can only ask, and everything they say is untrusted.

## Names and versions

The **id** is a lower-case letter and then 1 to 63 lower-case letters and digits. It never changes,
and everything else is named after it. A **version** says which **channel** it is on:

| Channel | Version | A server on this channel is offered |
|---|---|---|
| Nightly | `2026.12.22-nightly.1` | nightly |
| Testing | `2026.12.22-testing.1` | testing |
| Alpha | `0.5.0-alpha` | alpha, beta and stable |
| Beta | `0.5.0-beta` | beta and stable |
| Stable | `0.5.0` | stable |

A numbered version is `MAJOR.MINOR.PATCH`, with `-alpha` or `-beta` (and `.N` when there are several)
for a pre-release, which comes before its release. The `witty.json` in a module's repository always has
one.

A testing or nightly build is dated: the day in UTC with no leading zeros, and which build of that day
it is, from 1. `witty pack` writes the date into the package. Such a build also has a **line**, as
`"line": "0.5"`: the release it leads to. A numbered version never has one, because its line is its own
first two numbers.

A date and a number can't be compared, and neither can a nightly and a testing build. Within one kind,
newer is as you would expect. Where a range of versions is asked for (`server`, `requires`, `uses`), a
dated build is known by its line: it fits when some version of that line, pre-releases included, fits
the whole range.

**Updating** stays on the channel and only goes forward. **Changing the channel** installs the newest
build the new channel offers that the server can run and that opens the data the module has, whatever
its number. When there is none, nothing changes and the server says why: there is no build on the
channel, its builds need another server or module API, or the data is newer than they keep or older than
they can bring up to date (`data.format` and `data.migratesFrom` in the manifest).
`witty_manifest::release` has these rules, so every server, app and tool decides the same.

## The module folder

`witty.json` at the root is [the manifest](reference/manifest.md). It names everything else in the
module by a relative path: routes, screens files, views, settings, the icon and the description. The
tool `witty check` reads all of it and says what is wrong, with a code explained in
[errors](reference/errors.md). A manifest is at most 256 KB.

## What a module is made of

- **Processes**: programs of its own, each an OS process the host starts and stops. One is `always`
  running or starts `on-demand`. A `helper` is a program that runs apart from the module's main one.
- **Routes**: an OpenAPI 3.1 document. Each operation says who may call it with `x-witty-auth`.
- **Views**: web apps an app shows in a frame, which talk to it over [the bridge](VIEWS.md).
- **Screens**: files the apps draw natively, under [screens](screens).
- **Extension points and shared features**: see [EXTENSION-POINTS.md](EXTENSION-POINTS.md).

There is no module that is part of the server, and code shared between modules is an ordinary crate.

## How `server` and `api` fit

`server` is a range within one series of servers, read exactly as written: nothing widens it. `api` is
the lowest module API minor the module needs. A server refuses a module outside either, and says
which. It never runs a module of another API.

`status` is `stable`, `beta`, `experimental` or `incomplete`. The last two need `statusNote`, and a
server installs them only when an administrator agrees. The status that counts is the one in the
signed package, not what a catalogue says.

## The protocol

A host and a module's process talk HTTP with JSON over a local socket, never a network port. The host
starts the process with the two socket addresses, and writes it a token and a secret on standard
input. The process answers [what a host calls](reference/module-api.md) and calls
[what the host offers](reference/host-api.md). Every call for a person carries a token that can do no
more than both the person and the module may. A host's answer is at most 8 MB unless it is a stream.

## Permissions

A module gets nothing it doesn't ask for in `permissions`, each with a reason an administrator reads,
and nothing they refuse. See [capabilities](reference/capabilities.md) and [SANDBOX.md](SANDBOX.md).

## Releases, catalogues and withdrawals

A release is a `.wmod` package for each system (`<id>-<version>-<os>-<arch>.wmod`, or `-any` when it
has no program), signed with its publisher's Ed25519 key. `witty pack`, `sign` and `verify` make and
check them; [RELEASING.md](RELEASING.md) says how a repository publishes them.

A store lists releases in [catalog.json](reference/catalog.md), signed with the store's own key. A
module stays with the key that signed its first package. Each version says its channel, a dated one its
line, and one that keeps data which formats it opens. An entry whose channel or line isn't its
version's is refused. Versions with a number come first, then testing builds, then nightly ones, each
newest first.

A module's name, summary, categories, icon and screenshots are those of the newest version on its
steadiest channel, so a nightly build never changes how a released module looks in a store. Each
picture is listed with its digest, size, type and dimensions, and a relative address is read from the
catalogue's own.

A publisher takes versions back with a signed [withdrawals.json](reference/withdrawals.md). A server
never picks a `broken` version on its own, and refuses one withdrawn for `security`.

## What a server may override

An administrator may let a server install something it would refuse, such as an unfinished version,
after a warning that names the risk. Which things, and how, is the server's to decide and document. An
override never adds a permission the manifest doesn't ask for, and a version withdrawn for security is
never one.

## Moving from API 6

[PORTING-FROM-API-6.md](PORTING-FROM-API-6.md) says where everything went.
