# Releasing a module

A module made with WittySDK (module API 7) gets two small workflow files from `witty new`. They call reusable
workflows in this repository, so the checks and the release steps are the same for every module and are fixed in one
place.

| File in the module | Calls | When |
|---|---|---|
| `.github/workflows/ci.yml` | `module-ci.yml` | a push to `main`, a pull request, or by hand |
| `.github/workflows/release.yml` | `module-release.yml` | a tag that starts with `v` |
| `.github/workflows/withdraw.yml` | `module-withdraw.yml` | by hand, from the Actions tab |
| `.github/workflows/build.yml` | `module-build.yml` | by hand, from the Actions tab |

A module that was made before, or ported from API 6, gets the same files with `witty workflows` (below).

**Where it runs.** Linux, macOS and Windows on GitHub's runners. The modules in the `wittywilla` account run
their Linux jobs on our own machine when the change is ours; a fork's pull request and everybody else's module
never do.

**Views in a browser.** A module whose `package.json` has a `browser` script gets a job that builds it (`npm run
build`, when there is one) and runs `npm run browser` on Ubuntu with headless Chrome. `CHROME` is the browser's
path, `CHROME_FLAGS` the flags to start it with (headless, muted, no autoplay), and `CI` is set, so the script may add
`--no-sandbox`. Nothing to write in `ci.yml`: the job finds the script.

**System libraries on Linux.** `module-ci.yml` installs a webview's libraries (`libwebkit2gtk-4.1-dev`,
`libgtk-3-dev`) when the module's `Cargo.lock` has `wry` or `webkit2gtk`. Others go in its `linux-packages` input,
in the module's `ci.yml` (`with: { linux-packages: "libudev-dev" }`); `witty workflows` then sees the file as
changed, so keep that one line when you run it with `--force`.

**Which version of the workflows.** For now both callers name the branch `testing`, as in
`wittywilla/WittyMediaSDK/.github/workflows/module-ci.yml@testing`, and the workflows install `witty` from that
same branch with `uses: wittywilla/WittyMediaSDK@testing`. When 0.10.0 is tagged, replace the ref with the tag
everywhere (`testing` appears in four files of the module, and in `module-ci.yml`, `module-release.yml`,
`module-withdraw.yml` and `module-build.yml` here; a check in `sdk.yml` makes sure it is one ref). A branch moves, so until then a module's CI can change without
a change in the module.

## CI

On every push to `main` and every pull request, on Linux, macOS and Windows:

1. `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`.
2. The module's web tests, when `package.json` has a `test` script.
3. `witty check --strict`, `witty test` and `witty pack` (unsigned) from the `wittywilla/WittyMediaSDK` action.
4. On a pull request only, `witty needs-bump`: it fails when the module's code changed since the tag `v<version>` and
   `witty.json` still says that version. A tag never moves, so what changed would never reach anyone. `*.md`, `docs/`
   and `.github/` don't count. Raise the version with `witty bump`.

CI and release build with the module's `rust-toolchain.toml` when it has one, else with the SDK's own Rust (1.100.1), so
a lint that only a newer Rust knows never fails a module that passes at home. Set another with `with: rust: "<version>"`
in the caller of `module-ci.yml`.

## Releasing

1. `witty bump` (add `--note "what changed"` to write the changelog entry), commit and merge.
2. Tag the commit `v<version>` and push the tag. The tag has to equal the `version` in `witty.json`, or the release
   stops at its first job.

`release.yml` then runs four jobs, each with only the permissions it needs (`permissions: {}` is the default of the
whole workflow):

| Job | What it does | Holds |
|---|---|---|
| `prepare` | checks that the tag equals the version, runs `witty check --strict`, the module's web tests, and finds the section of `CHANGELOG.md` for this version with `witty changelog` | `contents: read` |
| `build` | on each system, builds and packs the module without a signature: linux x64, arm64, 32-bit ARM (armv7) and x86 (musl), macOS arm64 and x64, Windows x64 and arm64, and FreeBSD x64 (in a virtual machine). A module with native parts (a helper, or bundled files) is packed for 32-bit Linux and FreeBSD only when its `bundled` entries list files for them; the `platforms` input of the workflow narrows the list. A module with no program is the same everywhere, so it is packed on Linux only. When `package.json` has a `build` script, it runs first | `contents: read` |
| `sign` | in the `release` environment, signs those exact packages with `witty sign`, then checks that every package is one module, at the tag's version, signed by one key | the secret `WITTY_KEY` and nothing of the repository: no checkout, no permissions |
| `publish` | makes the GitHub release with the signed packages and the changelog section as its text | `contents: write`, and runs no code of the module |

A version with a `-` in it, such as `1.2.0-beta.1`, becomes a pre-release. Without a section for the version in
`CHANGELOG.md`, GitHub writes the release notes from the merged changes.

`witty sign` opens a package as a file and adds its signature. It doesn't run anything in it, and every other file
in the package stays byte for byte as `build` made it, so the key is only ever next to what `build` made, never
next to the module's code.

## Testing and nightly builds

A testing or nightly build is a package to try before there is a release. Its version is a date, such as
`2026.12.22-testing.1`, and it says which release it leads to ([Names and versions](SPEC.md#names-and-versions)).
On your computer:

```
witty pack --channel testing --build 1                      # today, in UTC
witty pack --channel nightly --date 2026-12-22 --build 2
```

The date and the line go into the package's `witty.json` only. The one in your repository keeps its number, and the
line is taken from it: `0.5.0-alpha` gives `"line": "0.5"`. Count `--build` up for each build of a day, since a
version that was installed can't change what is in it. WittyStudio's Package page makes the same packages and shows
the version first.

For every system at once, run the module's **build** workflow from the Actions tab (channel, build). It checks, tests
and packs the module as `build` does for a release, and leaves the packages as artifacts of the run. They aren't
signed, there is no tag and no release, nothing is published, and it needs no secret. Sign them with `witty sign`
before they go into a catalogue.

## Setting it up once

**1. A key.** Run `witty keygen publisher.key` on your own computer. It writes the private key, which is never
written over a file that is there, and shows the public key (`ed25519:...`). Keep a copy of the private key
somewhere safe: without it you can't release updates, and the `.gitignore` of a new module already ignores `*.key`.
The public key is the publisher's identity: a catalogue lists a module under the key that signed its first package.

A key the old tools made is a PEM file (`-----BEGIN PRIVATE KEY-----`), which witty no longer reads.
`witty key convert old.pem publisher.key` writes the same key in today's form, so its public key, and
every store's trust in it, stays as it is. The project's own repositories move in one switch-over the
owner runs, `scripts/convert-witty-keys.sh`.

**2. An environment.** In the repository, **Settings → Environments → New environment**, named `release`:

- Add yourself, and anyone else who may approve a release, as **Required reviewers**. Nothing is signed until one of
  them approves the `sign` job. Before approving, look at the job's summary after it ran, or the artifacts of
  `build`: it names the module, version and key.
- Under **Deployment branches and tags**, allow tags that match `v*` only.
- Add the secret `WITTY_KEY` to the environment, not to the repository: the contents of `publisher.key`, all of it
  (one line of base64). Only the `sign` job can read it.

**3. Rules for tags** (optional, recommended). In **Settings → Rules**, a ruleset that stops others from moving or
deleting a `v*` tag.

## Adding the workflows to an existing module

```
witty workflows
```

writes `ci.yml`, `release.yml`, `withdraw.yml` and `build.yml` in `.github/workflows`, and a `.gitignore` when there is none. It
touches nothing else. A workflow that is there and differs from the standard is refused (and then none is written)
unless you run `witty workflows --force`; a `.gitignore` is never changed, so add `/target`, `/.witty`, `/dist` and
`*.key` to yours. The same command in a module that is up to date writes nothing.

**Checks of a module's own before a release** go into `.github/workflows/gate.yml`, a reusable workflow (`on: workflow_call`)
that reads the code and nothing more. Run `witty workflows` once it is there: `release.yml` and `build.yml` then call it
first, and make no package unless it passes. The file is the module's own and is never written over. A job put into one
of the standard files instead is never lost either: `witty workflows --force` stops, writes nothing and names the job.

## Withdrawing a version

A version that turns out broken or unsafe is withdrawn: hosts stop offering it, and (for `security`) stop it where
it runs. The list is `withdrawals.json` and `withdrawals.json.sig` in the module's folder ([format](reference/withdrawals.md)).
It is signed with the same key. Run the module's **withdraw** workflow from the Actions tab (action, version,
severity, reason): it signs the list in the `release` environment with `WITTY_KEY` and commits both files. Or, on the
computer that has `publisher.key`:

```
witty withdraw 1.2.3 --severity broken --reason "It lost the person's settings on update." --key publisher.key
witty restore 1.2.3 --key publisher.key       # takes it back
```

Commit both files, and put them where the catalogue's entry for the module points (`--withdrawn <url>` of
`witty catalog add`). A list that exists is only changed by the key that signed it.

## Adding a module to a catalogue

A catalogue is the list a store offers; [its format](reference/catalog.md) is signed by the store's own key. The
person who runs the store adds each release:

```
witty catalog add dist/*.wmod --catalog catalog.json --base https://example.com/downloads --changelog CHANGELOG.md
witty catalog sign --catalog catalog.json --key store.key
witty catalog check --catalog catalog.json
```

`--base` is the address (or a folder) the packages are downloaded from. Take the packages from the release, signed.
Each version is listed with the channel its version says, and testing and nightly packages are added in the same way.
The module's `icon` and `screenshots` are copied to `images/<id>/` beside the catalogue and listed from there, so put
that folder where the catalogue is served. An icon is an SVG or PNG of at most 1 MB. A screenshot is a PNG, JPEG or
WebP of at most 4 MB. Both come from the newest version on the steadiest channel, like the module's name and summary.
The key that signed a module's first package becomes its publisher in that catalogue, and a package signed with
another key is never listed for it.

## The commands the workflows use

`witty check --strict`, `witty test`, `witty pack`, `witty needs-bump`, `witty changelog <version>` (prints what
`CHANGELOG.md` says under that version, exit 1 when there is nothing), `witty sign <package>... --key <file>`,
`witty verify <package>`. Each can be run by hand to see what CI sees.

**A module that isn't at the top of its repository.** Give the shared workflows the folder `witty.json` is in:
`with: { dir: crates/mymodule }`, in each file that calls one. `package.json` and `CHANGELOG.md` stay at the top.
