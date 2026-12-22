<!-- Made by witty-engine from the schemas. Don't edit it: WITTY_GEN=write cargo test -p witty-engine -->

# native.json

A list, in the module's signed package, of the native files the module may download and run. A file is made runnable only if its name, SHA-256, size, os and arch all match an entry, so the signature covers everything that runs.

A JSON list of at most 4096 entries, each:

| Field | Type | Required | |
| --- | --- | --- | --- |
| `name` | string | yes | The file's name, with no folder. It is the name it has in the module's native folder. |
| `sha256` | string | yes | The SHA-256 of the file's bytes, in lower case hex. |
| `os` | `"linux"`, `"macos"`, `"windows"`, `"freebsd"` | yes |  |
| `arch` | `"x86_64"`, `"aarch64"`, `"arm"`, `"x86"` | yes |  |
| `kind` | `"library"`, `"program"` | yes | A library the module loads, or a program it starts (which also needs the programs capability). |
| `size` | integer | yes | Its size in bytes. |
