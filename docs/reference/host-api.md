<!-- Made by witty-engine from the schemas. Don't edit it: WITTY_GEN=write cargo test -p witty-engine -->

# What a module calls on its host

WittyMediaServer Host API 7.0.0. The full types are in the Rust crate `witty-api`.

## hello

`GET /v1/hello`

Who the host is, and what this process may do.

Answers 200: `HostInfo`.

## renewToken

`POST /v1/token`

A fresh process token. Call before the current one expires.

Answers 200: `Token`.

## grants

`GET /v1/grants`

The capabilities an admin granted, and which optional ones were refused.

Answers 200: `Grants`.

## reportVersion

`POST /v1/version`

Say whether this version of the module works.

Takes `VersionReport`. Answers 204: nothing.

## listLibraries

`GET /v1/libraries`

The libraries the token may see.

Needs the capability `library.read`.

Answers 200: `Libraries`.

## createLibrary

`POST /v1/libraries`

Make a library that this module holds.

Needs the capability `library.write`.

Takes `LibraryNew`. Answers 201: `Library`.

## getLibraryScan

`GET /v1/libraries/{id}/scan`

Whether a library is being scanned, and how far the scan has got.

Needs the capability `library.read`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `id` | path | yes |  |

Answers 200: `LibraryScan`.

## rescanLibrary

`POST /v1/libraries/{id}/scan`

Start a scan of a library.

Needs the capability `library.write`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `id` | path | yes |  |

Answers 202: `ScanStarted`.

## cancelLibraryScan

`DELETE /v1/libraries/{id}/scan`

Cancel the scan that is running in a library this module holds or created.

Needs the capability `library.write`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `id` | path | yes |  |

Answers 204: nothing.

## putLibraryFile

`PUT /v1/libraries/{id}/files/{path}`

Write a new file into a library's folder, and have the host scan it.

Needs the capability `library.files.write`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `id` | path | yes | The library. |
| `path` | path | yes | The file's path in the library's folder, as one segment: 1 to 8 names with %2F between them. |
| `ratingSystem` | query | no | The rating system of the file's content rating: us-tv, mpaa or age. With rating, or not at all (400). |
| `rating` | query | no | The file's content rating in that system, such as TV-MA. The item the file makes has it from its first moment, so nobody whose limit it is over ever sees it; one the host doesn't know hides it from everyone whose profile is limited. An entry of putLibraryItems that names the file keeps it, unless it has a rating of its own. |

Answers 201: `LibraryFileWritten`.

## deleteLibraryFile

`DELETE /v1/libraries/{id}/files/{path}`

Take away a file this module wrote with putLibraryFile, and its item.

Needs the capability `library.files.write`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `id` | path | yes | The library. |
| `path` | path | yes | The file's path, as in putLibraryFile. |

Answers 204: nothing.

## listItems

`GET /v1/items`

Items, a page at a time.

Needs the capability `library.read`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `library` | query | no |  |
| `kind` | query | no |  |
| `module` | query | no | Only the items of this module: those its scan claimed, and those of the libraries it holds. |
| `moduleKind` | query | no | Only the items with this moduleKind. It is each module's own word, so give module with it unless every module's is meant. |
| `libraryKind` | query | no | Only the items of this kind of library. |
| `q` | query | no | Words to search for. |
| `ids` | query | no | Only these items: their ids separated by commas, at most 500 (an id with a comma in it can't be asked for this way). The answer holds those the person may see, in the order asked, and leaves out unknown ids and those the person may not see, without saying which. The other parameters narrow it further. |
| `limit` | query | no |  |
| `cursor` | query | no |  |
| `detail` | query | no | true adds the typed detail object to each item. |
| `watchedBy` | query | no | People's ids (strings) separated by commas, at most 50 (more is refused with 400): adds watched, what each of them has watched of the item, in the order asked. An unknown person is 404. Needs the capability history.read as well as library.read; without it the call is refused with 403 and WM2003. |
| `reaction` | query | no | 1 or -1: only the items the person the call acts for liked, or disliked (0 is refused with 400 and WM4051). Needs the capability reactions.read and a person: without the capability the call is refused with 403 and WM2003, without a person with 400 and WM4050. |
| `where` | query | no | Only the items with these facets: a JSON object of facet names, each with a value or a list of values of which one is enough, such as {"genre":"Drama","wittyplay.console":["snes","nes"]}. At most 16 names. See listFacets for the names there are; another name is refused with 400 and WM4052. |
| `minScore` | query | no | Only the items with at least this score, 0 to 10. An item without a score doesn't fit. |
| `sort` | query | no | What the items are put in order by: title (from A), added (from the oldest), year (from the oldest) or score (from the lowest); another word is refused with 400. The same ones go by title, and an item without the value comes last, also with desc. Left out, the order is the server's own (with ids, the order asked). |
| `desc` | query | no | true puts them the other way round: from Z, the newest or the highest. Needs sort. |
| `offset` | query | no | Starts after this many items, to show any part of a long list. Not with cursor. |

Answers 200: `ItemPage`.

## listFacets

`GET /v1/facets`

How many items there are of each genre, year or other facet.

Needs the capability `library.read`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `by` | query | yes | The facets to count, separated by commas, at most 16. Another name is refused with 400 and WM4052. |
| `library` | query | no |  |
| `kind` | query | no |  |
| `module` | query | no | Only the items of this module: those its scan claimed, and those of the libraries it holds. |
| `moduleKind` | query | no | Only the items with this moduleKind. It is each module's own word, so give module with it unless every module's is meant. |
| `libraryKind` | query | no | Only the items of this kind of library. |
| `q` | query | no | Words to search for. |
| `where` | query | no | Only the items with these facets: a JSON object of facet names, each with a value or a list of values of which one is enough, such as {"genre":"Drama","wittyplay.console":["snes","nes"]}. At most 16 names. See listFacets for the names there are; another name is refused with 400 and WM4052. |
| `minScore` | query | no | Only the items with at least this score, 0 to 10. An item without a score doesn't fit. |

Answers 200: `ItemFacets`.

## getItem

`GET /v1/items/{id}`

One item.

Needs the capability `library.read`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `id` | path | yes |  |
| `detail` | query | no | true adds the typed detail object to each item. |
| `watchedBy` | query | no | People's ids (strings) separated by commas, at most 50 (more is refused with 400): adds watched, what each of them has watched of the item, in the order asked. An unknown person is 404. Needs the capability history.read as well as library.read; without it the call is refused with 403 and WM2003. |

Answers 200: `Item`.

## updateItem

`PATCH /v1/items/{id}`

Change an item.

Needs the capability `library.write`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `id` | path | yes |  |

Takes `ItemPatch`. Answers 200: `Item`.

## deleteItem

`DELETE /v1/items/{id}`

Remove an item of a library this module holds.

Needs the capability `library.write`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `id` | path | yes |  |

Answers 204: nothing.

## setPlayRoute

`PUT /v1/items/{id}/play-route`

Set the route an item plays with: the module's own player, at /play/&lt;kind>/&lt;module id>/…

Needs the capability `library.write`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `id` | path | yes |  |

Takes `PlayRoute`. Answers 204: nothing.

## putItemReaction

`PUT /v1/items/{id}/reaction`

Set the reaction of the person this call acts for to an item.

Needs the capability `reactions.write`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `id` | path | yes |  |

Takes `ItemReaction`. Answers 204: nothing.

## readItemFile

`GET /v1/items/{id}/files/{index}`

Read one of an item's files, by its index or its relative path. Supports Range, at most 4 MiB a call.

Needs the capability `media.read`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `id` | path | yes |  |
| `index` | path | yes |  |
| `path` | query | no | The file by its relative path (see ItemFile.path), in place of index, which is then ignored (give 0). A path that leaves the item, with .. or a leading / or a drive, is refused with 400 and WM4010. |
| `Range` | header | no | The bytes wanted: bytes=a-b, bytes=a- or bytes=-n. Without it the whole file is answered. |

Answers 200: a stream of bytes.

## readScanFile

`GET /v1/scan/files`

Read part of a file the host sent to this module's scanIdentify, by Range, at most 1 MiB a call.

Needs the capability `media.read`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `library` | query | yes | The library, as scanIdentify gave it (Identify.library). |
| `path` | query | yes | The file, as scanIdentify gave it (Identify.path), or one directly beside it, with the same folder in front. A name beside it with no exact match finds the one file whose name differs only in ASCII case. |
| `Range` | header | yes | The bytes wanted: bytes=a-b or bytes=a-. |

Answers 206: a stream of bytes.

## getPicture

`GET /v1/pictures/{id}`

A picture the host keeps, by its id.

Needs the capability `library.read`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `id` | path | yes |  |

Answers 200: a stream of bytes.

## transcode

`POST /v1/transcode`

Make a playable stream from an item, a playout list, a network stream or a file of the module's.

Needs the capability `transcode`.

Takes `TranscodeRequest`. Answers 201: `TranscodeStream`.

## getSettings

`GET /v1/settings`

The module's settings.

Answers 200: `Settings`.

## putSettings

`PUT /v1/settings`

Change the server's settings for the module.

Takes `SettingsPut`. Answers 204: nothing.

## putMySettings

`PUT /v1/settings/me`

Set the settings the person this call acts for has of their own.

Takes `PersonSettings`. Answers 204: nothing.

## getSecret

`GET /v1/secrets/{name}`

A secret an admin entered.

Needs the capability `secrets`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `name` | path | yes |  |

Answers 200: `Secret`.

## listStore

`GET /v1/store`

Store entries by key prefix.

Needs the capability `store`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `prefix` | query | no |  |
| `cursor` | query | no |  |

Answers 200: `StoreList`.

## getStore

`GET /v1/store/{key}`

One store entry.

Needs the capability `store`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `key` | path | yes |  |

Answers 200: `StoreValue`.

## putStore

`PUT /v1/store/{key}`

Write a store entry; with If-Match, only if unchanged.

Needs the capability `store`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `key` | path | yes |  |
| `If-Match` | header | no | The version expected. |

Takes `StorePut`. Answers 200: `StoreValue`.

## deleteStore

`DELETE /v1/store/{key}`

Remove a store entry.

Needs the capability `store`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `key` | path | yes |  |

Answers 204: nothing.

## notify

`POST /v1/notify`

Send a notification.

Needs the capability `notify`.

Takes `Notification`. Answers 202: nothing.

## jobProgress

`POST /v1/jobs/progress`

Report how far a job run has got.

Needs the capability `jobs`.

Takes `Progress`. Answers 204: nothing.

## listUsers

`GET /v1/users`

Accounts, without contact details.

Needs the capability `users.read`.

Answers 200: `Users`.

## getUserLimits

`GET /v1/users/{id}/limits`

What a person's limits are.

Needs the capability `users.read`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `id` | path | yes |  |

Answers 200: `PersonLimits`.

## getFeature

`GET /v1/features/{name}`

Who provides a shared feature, at which version.

Needs the capability `features.use`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `name` | path | yes |  |

Answers 200: `Feature`.

## callFeature

`POST /v1/features/{name}/{call}`

Call a shared feature. Body and answer are the feature contract's.

Needs the capability `features.use`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `name` | path | yes |  |
| `call` | path | yes |  |

Takes `FeatureCall`. Answers 200: `FeatureAnswer`.

## emitEvent

`POST /v1/events`

Publish one of the module's declared events.

Needs the capability `events.emit`.

Takes `EmitEvent`. Answers 202: nothing.

## listTools

`GET /v1/tools`

The host's tools this process may start (programs).

Needs the capability `programs`.

Answers 200: `Tools`.

## getContainerEngine

`GET /v1/containers`

The container engine this computer has, if any.

Needs the capability `containers`.

Answers 200: `ContainerEngine`.

## listPlaces

`GET /v1/files/places`

The drives and usual folders of the server's computer, to start browsing from. Only for an administrator's call: anyone else gets 403 (WM4004).

Needs the capability `files.browse`.

Answers 200: `Places`.

## listFolder

`GET /v1/files/folder`

The entries of a folder of the server's computer, a page at a time: folders first, then files, each by name. Only for an administrator's call (403, WM4004). A network path is refused (400, WM4005). A folder that can't be read has no entries and a note, and in a container the numbers to compare with the folder's owner. Never gives what is in a file.

Needs the capability `files.browse`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `path` | query | yes | The folder's whole path. |
| `showHidden` | query | no | Also give hidden entries. |
| `limit` | query | no | Entries in a page; 100 when left out. |
| `offset` | query | no | Entries to skip; 0 when left out. |

Answers 200: `Folder`.

## getStatsCatalog

`GET /v1/stats`

What the server can show this person: sections, series, ranges.

Needs the capability `stats.read`.

Answers 200: `StatsCatalog`.

## getStatsNow

`GET /v1/stats/now`

One reading of the state of things, as this person may see it.

Needs the capability `stats.read`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `sections` | query | no | A comma separated list of section ids to include: server, cpu, temperature, memory, gpu, disks, diskio, network, process, modules, streams, games, libraries, logs. Left out or empty: every section this person may have. |

Answers 200: `StatsNow`.

## putHistory

`PUT /v1/history/{item}`

Record how far a person got in an item, or that they finished it.

Needs the capability `history.write`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `item` | path | yes |  |

Takes `HistoryPut`. Answers 204: nothing.

## getStatsHistory

`GET /v1/stats/history`

Charts' worth of past readings. Only for a person with the whole machine.

Needs the capability `stats.read`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `range` | query | yes | 15m, 1h, 6h, 24h, 7d, 30d or 90d. |
| `series` | query | no | A comma separated list of series names. Left out or empty: every series. |

Answers 200: `StatsHistory`.

## getStatsDrives

`GET /v1/stats/drives`

What each disk says about its own health. Only for a person with the whole machine.

Needs the capability `stats.read`.

Answers 200: `StatsDrives`.

## getStatsReport

`GET /v1/stats/report`

The libraries, what is in them and what has gone on.

Needs the capability `stats.read`.

Answers 200: `StatsReport`.

## getTranscode

`GET /v1/transcode/{session}`

Whether a transcode session still exists.

Needs the capability `transcode`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `session` | path | yes |  |

Answers 204: nothing.

## endTranscode

`DELETE /v1/transcode/{session}`

End a transcode session.

Needs the capability `transcode`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `session` | path | yes |  |

Answers 204: nothing.

## changeTranscode

`PATCH /v1/transcode/{session}`

Lower or raise the limits of a running stream.

Needs the capability `transcode`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `session` | path | yes |  |

Takes `TranscodeLimits`. Answers 204: nothing.

## createTicket

`POST /v1/tickets`

Make a ticket for a prefix of the module's own routes.

Takes `TicketRequest`. Answers 201: `RouteTicket`.

## itemsAllowed

`POST /v1/items/allowed`

Whether a person's profile limits allow each item.

Needs the capability `library.read`.

Takes `AllowedRequest`. Answers 200: `Allowed`.

## renameLibrary

`PATCH /v1/libraries/{id}`

Rename a library this module holds.

Needs the capability `library.write`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `id` | path | yes |  |

Takes `LibraryRename`. Answers 200: `Library`.

## deleteLibrary

`DELETE /v1/libraries/{id}`

Remove a library this module holds, with its items.

Needs the capability `library.write`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `id` | path | yes |  |

Answers 204: nothing.

## putLibraryItems

`PUT /v1/libraries/{id}/items`

Set the whole content of a library this module holds.

Needs the capability `library.write`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `id` | path | yes |  |

Takes `LibraryEntries`. Answers 200: `LibraryItemIds`.

## putItemPicture

`PUT /v1/items/{id}/pictures/{kind}`

Set a picture of an item of a library this module holds.

Needs the capability `library.write`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `id` | path | yes |  |
| `kind` | path | yes | poster, backdrop, logo or thumbnail. Any other is refused with 400. |

Answers 200: `PictureMade`.

## deleteItemPicture

`DELETE /v1/items/{id}/pictures/{kind}`

Remove a picture of an item of a library this module holds.

Needs the capability `library.write`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `id` | path | yes |  |
| `kind` | path | yes | poster, backdrop, logo or thumbnail. Any other is refused with 400. |

Answers 204: nothing.

## startSession

`POST /v1/sessions`

Say that a person starts playing.

Needs the capability `sessions`.

Takes `PlayStart`. Answers 201: `PlaySession`.

## changeSession

`PATCH /v1/sessions/{id}`

Say where a play session is, for now playing.

Needs the capability `sessions`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `id` | path | yes |  |

Takes `PlayChange`. Answers 200: nothing.

## endSession

`DELETE /v1/sessions/{id}`

End a play session.

Needs the capability `sessions`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `id` | path | yes |  |

Answers 204: nothing.

## addAudit

`POST /v1/audit`

Write a row in the server's audit trail.

Needs the capability `audit`.

Takes `AuditEntry`. Answers 204: nothing.

## listAudit

`GET /v1/audit`

This module's own audit rows.

Needs the capability `audit`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `limit` | query | no |  |
| `cursor` | query | no |  |

Answers 200: `AuditPage`.

## verifyNative

`POST /v1/native/verify`

Check a downloaded file against the module's native.json, and make it runnable.

Needs the capability `native.run`.

Takes `NativeFile`. Answers 200: `NativePath`.

## removeNative

`DELETE /v1/native/{name}`

Remove a file from the module's native folder.

Needs the capability `native.run`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `name` | path | yes |  |

Answers 204: nothing.

## getRoomSupport

`GET /v1/rooms`

Whether this system can close a room, and what is missing.

Needs the capability `rooms.run`.

Answers 200: `RoomSupport`.

## startRoom

`POST /v1/rooms`

Start one of the module's programs in a closed room.

Needs the capability `rooms.run`.

Takes `RoomStart`. Answers 200: `RoomStarted`.

## stopRoom

`DELETE /v1/rooms/{id}`

End a room.

Needs the capability `rooms.run`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `id` | path | yes |  |

Answers 204: nothing.

## putWake

`PUT /v1/wakes/{key}`

Ask the host to start the module at a time, and tell it with the event wake.due.

Needs the capability `jobs`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `key` | path | yes | The wake's name: 1 to 64 characters of a-z, 0-9 and -. |

Takes `WakePut`. Answers 204: nothing.

## deleteWake

`DELETE /v1/wakes/{key}`

Take a wake away.

Needs the capability `jobs`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `key` | path | yes | The wake's name. |

Answers 204: nothing.

## getActivity

`GET /v1/activity`

How many play sessions are active on the server now.

Answers 200: `PlayingNow`.

## putActivity

`PUT /v1/activities/{key}`

Show something the module is doing on the host's Tasks page, or change what is shown.

Needs the capability `jobs`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `key` | path | yes | The activity's name: 1 to 64 characters of a-z, 0-9 and -. |

Takes `ActivityPut`. Answers 204: nothing.

## deleteActivity

`DELETE /v1/activities/{key}`

Take an activity off the Tasks page.

Needs the capability `jobs`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `key` | path | yes | The activity's name. |

Answers 204: nothing.

## getFolderSpace

`GET /v1/folders/{setting}/space`

The free and total space of the volume a folder setting points at.

Needs the capability `files.read` or `files.write`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `setting` | path | yes | The name of a setting with format folder. |

Answers 200: `FolderSpace`.

## ratingsAllowed

`POST /v1/ratings/allowed`

Whether a person's profile limits allow each rating.

Needs the capability `users.read`.

Takes `RatingsAllowedRequest`. Answers 200: `RatingsAllowed`.

## getServer

`GET /v1/server`

The server's address, name and version.

Answers 200: `ServerInfo`.

## openSocket

`GET /v1/sockets/{operationId}`

Open a two-way WebSocket from this process to another process of the module.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `operationId` | path | yes | The route's operationId. |
| `witty-socket` | header | no | What stands in the route's path and its query, as base64url JSON. |

Answers 101: nothing.

## createTask

`POST /v1/tasks`

Show a task on the server's Tasks page, with a cancel button if it can be cancelled.

Needs the capability `tasks`.

Takes `TaskNew`. Answers 201: `TaskMade`.

## patchTask

`PATCH /v1/tasks/{id}`

Change a task: its progress, its line of detail, or end it.

Needs the capability `tasks` or `diagnose`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `id` | path | yes |  |

Takes `TaskPatch`. Answers 204: nothing.

## writeBeside

`PUT /v1/items/{id}/beside/{name}`

Write a small file beside an item, under a name the module's beside list allows.

Needs the capability `files.writeBeside`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `id` | path | yes |  |
| `name` | path | yes | The file's name: a plain name (not empty, not . or .., no / or \, at most 255 bytes, no : and no control character) that matches one of the patterns in the permission's beside. Any other name is refused with 400 and WM4034, or 403 and WM2010. |

Answers 204: nothing.

## readBeside

`GET /v1/items/{id}/beside/{name}`

Read a file the module wrote beside an item.

Needs the capability `files.writeBeside`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `id` | path | yes |  |
| `name` | path | yes | The file's name: a plain name (not empty, not . or .., no / or \, at most 255 bytes, no : and no control character) that matches one of the patterns in the permission's beside. Any other name is refused with 400 and WM4034, or 403 and WM2010. |

Answers 200: a stream of bytes.

## deleteBeside

`DELETE /v1/items/{id}/beside/{name}`

Delete a file the module wrote beside an item.

Needs the capability `files.writeBeside`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `id` | path | yes |  |
| `name` | path | yes | The file's name: a plain name (not empty, not . or .., no / or \, at most 255 bytes, no : and no control character) that matches one of the patterns in the permission's beside. Any other name is refused with 400 and WM4034, or 403 and WM2010. |

Answers 204: nothing.

## getItemLocation

`GET /v1/items/{id}/location`

The absolute path of an item's file or folder, for a helper process that opens it directly.

Needs the capability `media.read.direct`.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `id` | path | yes |  |

Answers 200: `ItemLocation`.

## getEncoders

`GET /v1/system/encoders`

The video encoders the host's FFmpeg can really open.

Needs the capability `transcode`.

Answers 200: `EncoderList`.

## readUpload

`GET /v1/uploads/{id}`

Read a file a person uploaded for one of this module's page commands. Supports Range.

| Parameter | In | Required | |
| --- | --- | --- | --- |
| `id` | path | yes |  |

Answers 200: a stream of bytes.

## Events

| Event | Data | |
| --- | --- | --- |
| `library.scan.finished` | `ScanFinished` | A library scan finished. |
| `library.scan.started` | `ScanStartedEvent` | A library scan started. Needs the capability scans.read to subscribe. |
| `library.scan.progress` | `ScanProgress` | A scan has looked at more files: done of them looked at, found taken in as items. Sent at most once a second for each scan. Needs the capability scans.read to subscribe. |
| `library.item.added` | `ItemChange` | An item was added. |
| `library.item.changed` | `ItemChange` | An item changed. |
| `library.item.removed` | `ItemChange` | An item was removed. |
| `library.items.changed` | `ItemsChange` | Items of one kind in a library were added, changed or removed, gathered into one event: at most one each 5 seconds for a library and kind, with at most 500 ids in each list (more come in the next). Subscribe to this one in place of library.item.added, changed and removed unless each item matters at once: a scan of a large library sends those thousands of times. |
| `item.reaction.changed` | `ItemReactionChanged` | A person liked, disliked or cleared an item (putItemReaction, or an app). Needs the capability reactions.read to subscribe. |
| `library.removed` | `LibraryRemoved` | An administrator removed a library. |
| `user.deleted` | `UserDeleted` | An account was deleted: remove everything kept about it. |
| `user.limits.changed` | `UserLimitsChanged` | What a person may see or play changed: their age limit, the kinds of media and of channel turned off for them, or a module's parental features. A module with streams running for them checks those again at once. Needs the capability users.read to subscribe. |
| `playback.started` | `PlaybackChange` | Someone started playing an item. |
| `playback.stopped` | `PlaybackChange` | Someone stopped playing an item. |
| `settings.changed` | `SettingsChanged` | Settings changed: an admin changed the module's, or a person their own. The keys are the ones changed. |
| `session.stopped` | `SessionStopped` | The server ended a play session: screen time ran out, the kind was turned off, the person signed out. |
| `transcode.ended` | `TranscodeEnded` | A session ended that takes a stream in, a live one or a recording, or that reads the media from a route of the module: done when the stream ended, stopped when the module ended it, or encrypted, unreachable, disk, refused or source. Words only, never an address or a path. |
| `wake.due` | `WakeDue` | A wake the module set with putWake is due. The host started the process that gets this. |
| `room.ended` | `RoomEnded` | A room the module started has ended, and why. |
| `activity.changed` | `PlayingNow` | The server went from nobody playing to someone playing, or back. Sent only on those two crossings, so a module that rests a long job while people watch costs nothing when idle. Needs no capability: it says how many, never who or what. |
| `task.cancelled` | `TaskCancelled` | An administrator cancelled a task of this module from the Tasks page, or a diagnose the host made. The module stops the work, and must still end the task with patchTask: state cancelled (or done or failed), within 10 seconds for a diagnose. Needs the capability tasks or diagnose to subscribe. |
