<!-- Made by witty-engine from the schemas. Don't edit it: WITTY_GEN=write cargo test -p witty-engine -->

# withdrawals.json

A module's signed list of withdrawn versions, kept beside the module and read by every host and store that offers it. A release can't be taken back from everyone who has seen it, so the list says which versions to stop offering: broken ones are never installed on their own, and ones withdrawn for security are refused. The list is signed by the module's publisher: the file `withdrawals.json.sig` holds one line, `ed25519:<public key> <signature of the exact bytes of this file>`, both in base64.

| Field | Type | Required | |
| --- | --- | --- | --- |
| `$schema` | string | no |  |
| `format` | `1` | yes | The format of this file. A reader that doesn't know it refuses the file. |
| `module` | string | yes | The module's id. It is inside what is signed, so one module's list can't be passed off as another's. |
| `withdrawn` | list of [entry](#entry) | yes | The versions taken back: numbered versions, then testing, then nightly builds, each newest first. |

## entry

One version taken back, and why.

| Field | Type | Required | |
| --- | --- | --- | --- |
| `version` | [release](#release) | yes |  |
| `severity` | `"broken"`, `"security"` | yes | broken: warn, and never install it on its own. security: refuse it, and stop using it where it is in use. |
| `reason` | string | yes | Why, for the people who read it: one line of at most 500 characters. |
| `at` | string | yes | When it was withdrawn, as RFC 3339. |

## release

A version, which says its channel: `1.2.3` is stable, `1.2.3-alpha` or `1.2.3-alpha.2` alpha, and `1.2.3-beta` or `1.2.3-beta.2` beta. A build that is work in progress has its date in UTC and which build of that day it is: `2026.12.22-testing.1` or `2026.12.22-nightly.1`. A date is never compared with a number.

A value of the type: string, matching `^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-(alpha|beta)(\.(0|[1-9][0-9]*))?)?$|^[1-9][0-9]{3}\.([1-9]|1[0-2])\.([1-9]|[12][0-9]|3[01])-(testing|nightly)\.[1-9][0-9]*$`.
