<!-- Made by witty-engine from the schemas. Don't edit it: WITTY_GEN=write cargo test -p witty-engine -->

# catalog.json

The list a server reads from a store, at most 8 MB. Modules are sorted by id, and each module's versions newest first. It is signed by the store's own key: the file `catalog.json.sig` holds one line, `ed25519:<public key> <signature of the exact bytes of this file>`, both in base64. A reader ignores fields it doesn't know, and refuses a format newer than it reads. Each module's publisher is the key that signed its first package, and a package signed with another key is never listed for it.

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
| `versions` | list of [version](#version) | yes | Its versions, newest first. |
| `withdrawn` | string | no | The address of the module's signed list of withdrawn versions, withdrawals.json. |

## version

One version of a module.

| Field | Type | Required | |
| --- | --- | --- | --- |
| `version` | [semver](#semver) | yes |  |
| `api` | string | yes | The module API minor it needs: "7" or "7.N". |
| `server` | string | yes | The server versions it runs on, as in witty.json. |
| `status` | `"stable"`, `"beta"`, `"experimental"`, `"incomplete"` | yes |  |
| `statusNote` | string | no | One line on what is missing or may break. |
| `capabilities` | list of string | yes | The capabilities it asks for, so a store can show what it will want before anything is downloaded. |
| `viewImages` | list of string | no | The outside hosts the module's views may load pictures from (views.&lt;name>.images in witty.json), without repeats and sorted, so a store can show them with the capabilities before anything is downloaded. Left out when there are none. |
| `ports` | list of object | no | The ports the module may bind on the home network (permissions[].ports in witty.json), sorted and without repeats, so a store can show them with the capabilities before anything is downloaded. Left out when there are none. |
| `published` | string | yes | When it was listed, as RFC 3339. |
| `screens` | object | no | What its screens add to the apps, as witty_screens::Summary says it: taken from the screens files in the package. Left out without any. |
| `adds` | object | no | What else it adds to a server. Left out when it adds nothing. |
| `changelog` | string | no | What changed, as Markdown, at most 20000 characters. |
| `packages` | list of [package](#package) | yes | The package for each platform, sorted by platform. |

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
| `url` | string | yes |  |
| `size` | integer | yes | In bytes, at most 4 GB. |
| `sha256` | string | yes | The digest of the whole file, in lowercase hexadecimal. |

## key

A value of the type: string, matching `^ed25519:[A-Za-z0-9+/]{43}=$`.

## semver

Semantic version; a pre-release names the channel (alpha or beta).

A value of the type: string, matching `^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-(alpha|beta)(\.[0-9]+)?)?$`.
