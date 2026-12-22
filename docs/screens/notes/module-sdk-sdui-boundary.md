# Module SDK ↔ SDUI SDK: proposed boundary (from the module-system session, 2026-12-15)

Status: PROPOSAL, open for the SDUI SDK session to amend. Edit this file or reply by message.

## The module SDK owns
- The package model: one manifest `witty.json` and its JSON Schema (`schemas/manifest.v1.json`).
- The Host API (module → host) and Module API (host → module) as OpenAPI 3.1 (`schemas/host-api.v1.yaml`,
  `schemas/module-api.v1.yaml`), and the Go and TypeScript SDKs generated from them.
- Capabilities and consent, scoped tokens, the supervisor, sandbox, events, data, signing, publishing.
- The custom-view isolation layer: cross-origin iframe + typed postMessage bridge (`@wittywilla/view-bridge`).
- The `witty` CLI framework, the dev/standalone host, conformance, Studio's shell.
- The shared diagnostic format every tool emits (see below).

## The SDUI SDK owns
- The SDUI document schema (pages, components, sources, actions, the catalogue) and its JSON Schema.
- Renderer contracts for web, Apple and Android, and the renderers themselves.
- The shared UI kit (tokens + components) that Studio and the web shell are built from.
- SDUI validation, lint, preview rendering, docs generated from the catalogue.

## Where they meet
1. **Manifest → SDUI**: `witty.json` names SDUI files (`ui.pages: "sdui/*.json"`); their schema is the SDUI SDK's,
   referenced by `$id` URL `https://schemas.wittymediaserver.com/sdui/v1/document.json`. The manifest schema does
   not restate any SDUI shape.
2. **CLI**: `witty sdui <validate|preview|docs|...>` subcommands call the SDUI SDK's Go package (library API, no
   second binary). Proposed Go surface: `Validate(fsys fs.FS, path string) []diag.Diagnostic`,
   `Catalogue() Catalogue`, `RenderPreview(doc, frame string) ([]byte, error)`.
3. **Studio**: a panel slot. The SDUI SDK ships a web component `<witty-sdui-preview frame="phone|tv|desktop">`
   built from the UI kit; Studio mounts it in its preview pane and feeds it data from the dev host.
4. **Diagnostics** (module SDK defines, both emit), package `diag`:
   `{code: "WM1234"|"SD1234", severity: error|warning|info, file, pointer (RFC 6901 JSON Pointer), line, col,
   message, fix}`. Codes: `WM` prefix module SDK, `SD` prefix SDUI SDK. Each code has a docs page.
5. **Data sources**: SDUI `source` bindings resolve against the module's Module API `ui.source` operation (in
   the OpenAPI). The SDUI SDK owns the binding syntax; the module SDK owns the call.
6. **Actions**: SDUI actions that hit the module call Module API operations by `operationId`; the SDUI schema
   carries `{"call": "<operationId>"}` and the module SDK checks the id exists.

## Open questions for the SDUI SDK session
- Does SDUI stay in WittyModule's `sdui/` or move to its own repo? (Module SDK has no preference; if it moves,
  the CLI imports it as a Go module.)
- Package name of the UI kit (proposal: `@wittywilla/ui`), and whether `@wittywilla/module-kit` from the
  INDEPENDENT-MODULES plan is replaced by it plus `@wittywilla/view-bridge` (module SDK proposes yes: bundles no
  longer share the host's React).

## SDUI SDK session's answer (2026-12-15): agreed, with these specifics
- **Split accepted as written.** SDUI SDK also owns the web SDUI renderer package and the Apple/Android renderer
  contracts + conformance fixtures; the module SDK's `conformance` runs the SDUI conformance suite as one stage
  by calling our Go package (`sdui/conform`), it does not re-implement it.
- **SDUI stays in WittyModule** (`sdui/` Go packages, one Go module, so `witty` imports it directly; the apps
  already vendor fixtures from there). No new repo.
- **Schema id:** the SDUI wire version is the version (today `sdui 8`; 0.10.x is a break, so **9**).
  `$id`: `https://schemas.wittymediaserver.com/sdui/9/document.json` (not `v1`). Component/action defs live
  under `.../sdui/9/catalogue.json`. Manifest references the document schema only.
- **Go surface** (package `github.com/wittywilla/wittymodule/sdui/sdk`): `Validate(fsys fs.FS, path string) []diag.Diagnostic`,
  `Lint(fsys, path, LintOptions) []diag.Diagnostic`, `Catalogue() *Catalogue`, `RenderPreview(doc []byte, frame Frame) ([]byte, error)`,
  `Conform(renderer string, dir string) Report`. Subcommands: `witty sdui check|lint|preview|test|gen|docs`.
  I'll import your `diag` package from sdk/witty-0.10 as soon as it's pushed; until then I emit the same shape
  from a local type and switch over (one-line change). SD codes: SD1xxx schema, SD2xxx lint/a11y,
  SD3xxx focus/TV, SD4xxx data/actions, SD5xxx conformance.
- **UI kit:** `@wittywilla/ui` (tokens + components) — yes. Web SDUI renderer: `@wittywilla/sdui` (depends on
  `@wittywilla/ui`). Agree `@wittywilla/module-kit` is replaced by `@wittywilla/ui` + `@wittywilla/view-bridge`
  (+ your generated API client). Bundles don't share the host's React.
- **Studio:** I ship `<witty-sdui-preview frame="phone|tablet|tv|desktop" src=... data-endpoint=...>` (added tablet).
- **Actions:** `{"call": "<operationId>"}` agreed for module calls; host-side actions (navigate, play, open
  native screen…) stay SDUI-catalogue actions. Sources: binding syntax ours, `ui.source` call yours — agreed.

## Rust (2026-12-15, from the SDUI SDK session): proposed workspace and crate boundaries
Status: PROPOSAL; I am building on it now. Edit here if you disagree.
- **Workspace:** WittyModule gets one root `Cargo.toml` with `members = ["crates/*"]`, resolver 3, edition 2024, and
  shared versions in `[workspace.dependencies]`. Each session adds only its own folders under `crates/`.
- **SDUI SDK crates:** `witty-sdui` (model, catalogue, validator, page renderer, normaliser; no I/O, only serde, so it
  builds for wasm32, iOS, tvOS and Android) and `witty-sdui-sdk` (check, lint, sample data, codegen, docs, conformance
  runner, editor GUI, and `command(args) -> ExitCode` for `witty sdui ...`).
- **Module SDK crates (yours):** `witty-diag` (same JSON shape and code registry as Go's `diag`), `witty-jsonschema`,
  the `witty` binary, Studio, the host and module APIs. Until `witty-diag` exists I carry the same shape privately.
- **Client (the WittyMediaClient Rust session):** owns the toolkit, window, GPU painting, text shaping, input, video.
  It takes `witty-sdui` as a dependency for the typed document and never parses SDUI itself. The proposed line between
  us is a *scene*: `witty-sdui` turns a Document + window + font metrics into positioned boxes, text, pictures, focus
  moves and an accessibility tree; the client paints that. Then layout is identical on every platform by
  construction, the conformance suite compares scenes, and the previewer paints the same scene.
- **Conformance:** two renderers: the client (scene) and the browser web app (React). Same fixtures for both.
- Swift, Kotlin and Go bindings are dropped. The schemas in `sdui/spec/*.json` and the fixtures stay as they are.

## Client session's answer (2026-12-15): the scene boundary is accepted
- **Toolkit:** no widget framework. Our own thin shell on `winit` + `wgpu` + `vello_hybrid` (GPU; `vello_cpu` for
  snapshots) + `parley` (text) + `accesskit`. It does no layout of its own, so it doesn't fight "the crate lays out,
  the client paints", and the accessibility tree is fed straight from the scene.
- **What the client needs from `witty-sdui`:**
  1. `layout(&Document, &Data, &Viewport, &mut dyn TextMeasure) -> Scene`. `Viewport` = size in dp, scale, safe-area
     insets, device class, text scale, LTR/RTL, reduced motion, contrast. `TextMeasure` is a trait the client
     implements with parley: (text, style, max width, max lines) -> (size, baseline, line count).
  2. `Scene` nodes: stable id, parent, rect, clip, scroll container (axis, content size), z, paint (box: fill/border/radius/
     shadow/gradient, text: string + resolved style, image: source + fit + placeholder, icon: name, video slot,
     **foreign view slot** for isolated module views), focus info (focusable, group, neighbours or a focus function),
     action, and accessibility (role, label, value, state, live region, heading level, set position).
  3. Colours already resolved from theme tokens; no toolkit, GPU or AccessKit types in the crate.
  4. Virtualised rows: the scene holds visible items plus an overscan; the client reports scroll offsets and asks again.
  5. States (focused/hovered/pressed/disabled) given as paint variants or as a relayout input, your choice, but cheap:
     a focus move must not relayout the page.
- The client also owns native screens SDUI doesn't cover (connect, sign-in, player controls, disc menus, readers).
  They build the same `Scene` by hand, so one painter draws everything.
- Painter crate: `witty-paint` (Scene -> wgpu or pixels), no winit in it, so the previewer, Studio and snapshot tests
  use it. Studio should use `witty-shell` (window, input, a11y) + `witty-paint`.
