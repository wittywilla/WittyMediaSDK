<!-- Made by witty-engine from the schemas. Don't edit it: WITTY_GEN=write cargo test -p witty-engine -->

# catalog.json

The list a server reads from a store, at most 8 MB. Modules are sorted by id, and each module's versions by kind, newest first. What a module's entry says about it (its name, summary, categories, icon and screenshots) is from the newest version of its steadiest channel. It is signed by the store's own key: the file `catalog.json.sig` holds one line, `ed25519:<public key> <signature of the exact bytes of this file>`, both in base64. A reader ignores fields it doesn't know, and refuses a format newer than it reads. Each module's publisher is the key that signed its first package, and a package signed with another key is never listed for it.

| Field | Type | Required | |
| --- | --- | --- | --- |
| `$schema` | string | no |  |
| `format` | `7` | yes | The format of this file: the module API it is for. |
| `modules` | list of [module](#module) | yes | The modules, sorted by id. |

## module

One module, and every version of it that is listed.

| Field | Type | Required | |
| --- | --- | --- | --- |
| `id` | string | yes | The module's id. |
| `name` | string | yes | The name people see. |
| `summary` | string | yes | What it does, in a line. |
| `publisher` | [key](#key) | yes | The public key that signs the module's packages, as `ed25519:` and base64. |
| `repo` | string | yes | owner/name on GitHub, where releases are published. |
| `categories` | list of string | yes |  |
| `icon` | [picture](#picture) | no | Its icon. |
| `screenshots` | list of [picture](#picture) | no | Pictures of it, in the order to show them. None is an SVG. Left out when there are none. |
| `versions` | list of [version](#version) | yes | Its versions: stable, beta and alpha ones together, by number; then testing builds; then nightly ones. Each of the three newest first. |
| `withdrawn` | string | no | The address of the module's signed list of withdrawn versions, withdrawals.json. |

## version

One version of a module.

| Field | Type | Required | |
| --- | --- | --- | --- |
| `version` | [release](#release) | yes |  |
| `channel` | `"nightly"`, `"testing"`, `"alpha"`, `"beta"`, `"stable"` | yes | The channel it is on: the one its version says. |
| `line` | [line](#line) | no | The release a testing or nightly build leads to, as in its witty.json. Left out for a numbered version. |
| `data` | object | no | The data it keeps, so a server knows before a download whether the build can open what is there. Left out when it keeps none. |
| `api` | string | yes | The module API minor it needs: "7" or "7.N". |
| `server` | string | yes | The server versions it runs on, as in witty.json. |
| `status` | `"stable"`, `"beta"`, `"experimental"`, `"incomplete"` | yes |  |
| `statusNote` | string | no | One line on what is missing or may break. |
| `capabilities` | list of string | yes | The capabilities it asks for, so a store can show what it will want before anything is downloaded. |
| `viewImages` | list of string | no | The outside hosts the module's views may load pictures from (views.&lt;name>.images in witty.json), without repeats and sorted, so a store can show them with the capabilities before anything is downloaded. Left out when there are none. |
| `viewImageSettings` | list of string | no | What the settings are called whose address the module's views load pictures from too (views.&lt;name>.imageSettings in witty.json), without repeats and sorted: an administrator chooses those hosts after installing it. Left out when there are none. |
| `ports` | list of object | no | The ports the module may bind on the home network (permissions[].ports in witty.json), sorted and without repeats, so a store can show them with the capabilities before anything is downloaded. Left out when there are none. |
| `published` | string | yes | When it was listed, as RFC 3339. |
| `screens` | object | no | What its screens add to the apps, as witty_screens::Summary says it: taken from the screens files in the package. Left out without any. |
| `adds` | object | no | What else it adds to a server. Left out when it adds nothing. |
| `changelog` | string | no | What changed, as Markdown, at most 20000 characters. |
| `packages` | list of [package](#package) | yes | The package for each platform, sorted by platform. |

In `data`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `format` | integer | yes | The format it keeps its data in. |
| `migratesFrom` | integer | yes | The oldest format it can bring up to its own. |

In `ports`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `protocol` | `"udp"`, `"tcp"` | yes |  |
| `from` | integer | yes |  |
| `to` | integer | yes |  |

In `screens`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `pages` | list of object | no |  |
| `navigation` | list of string | no |  |
| `presets` | list of string | no |  |
| `libraryKinds` | list of string | no |  |
| `mediaKinds` | list of string | no |  |
| `settings` | boolean | no |  |
| `sources` | integer | no |  |
| `inserts` | integer | no |  |

In `pages`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `id` | string | yes |  |
| `kind` | string | yes |  |
| `title` | string | yes |  |

In `adds`:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `routes` | integer | no |  |
| `views` | list of string | no |  |
| `settings` | list of string | no |  |
| `data` | boolean | no |  |
| `features` | list of string | no |  |
| `scans` | list of string | no |  |

## package

A package to download, and what it must be.

| Field | Type | Required | |
| --- | --- | --- | --- |
| `platform` | string | yes | &lt;os>-&lt;arch>, such as linux-x64, or any-any for a module without programs. |
| `url` | string | yes | Its address or, in a folder used as a store, its path inside that folder. |
| `size` | integer | yes | In bytes, at most 4 GB. |
| `sha256` | string | yes | The digest of the whole file, in lowercase hexadecimal. |

## key

A value of the type: string, matching `^ed25519:[A-Za-z0-9+/]{43}=$`.

## release

A version, which says its channel: `1.2.3` is stable, `1.2.3-alpha` or `1.2.3-alpha.2` alpha, and `1.2.3-beta` or `1.2.3-beta.2` beta. A build that is work in progress has its date in UTC and which build of that day it is: `2026.12.22-testing.1` or `2026.12.22-nightly.1`. A date is never compared with a number.

A value of the type: string, matching `^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-(alpha|beta)(\.(0|[1-9][0-9]*))?)?$|^[1-9][0-9]{3}\.([1-9]|1[0-2])\.([1-9]|[12][0-9]|3[01])-(testing|nightly)\.[1-9][0-9]*$`.

## line

A release line, `X.Y`: every version `X.Y.*`, with its pre-releases.

A value of the type: string, matching `^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$`.

## picture

A picture a store shows, and what it must be.

| Field | Type | Required | |
| --- | --- | --- | --- |
| `url` | string | yes | Where to get it: an https address, or a path from the folder this file is in. |
| `sha256` | string | yes | The digest of the whole file, in lowercase hexadecimal. |
| `size` | integer | yes | In bytes, at most 4 MB. |
| `type` | `"image/png"`, `"image/jpeg"`, `"image/webp"`, `"image/svg+xml"` | yes | What it is. Only an icon may be an SVG. |
| `width` | integer | yes | In pixels. |
| `height` | integer | yes | In pixels. |
