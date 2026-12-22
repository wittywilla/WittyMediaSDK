# Third-party notices

WittyMediaSDK (AGPL-3.0-or-later, see LICENSE and NOTICE) includes the following third-party work.

| Component | Licence | Notes |
|---|---|---|
| Some icon shapes in `schemas/sdui/9/catalogue/icons.json` follow the shapes of [Material Icons](https://github.com/google/material-design-icons) by Google | Apache-2.0 | The paths are the catalogue's icons, drawn by every app. The licence text is at https://www.apache.org/licenses/LICENSE-2.0 and is stated in the file's `licence` field. The other shapes are WittyWilla's own. |
| The Inter typeface in `crates/witty-screens-assets/fonts`, by The Inter Project Authors | SIL Open Font License 1.1 | The letters every app draws and measures with: Inter 4.001's variable font, its optical size held at 14 (`Inter.ttf`, and `Inter.woff2` for browsers). The licence is `crates/witty-screens-assets/fonts/OFL.txt`. |
| The guide's typefaces in `crates/witty-screens-assets/fonts` (`Narrow`, `Mono`, `Serif`), cut from Noto Sans Condensed, Noto Sans Mono and Noto Serif, by The Noto Project Authors | SIL Open Font License 1.1 | The Latin, Greek and Cyrillic letters, under families of their own; `make-guide-fonts.py` beside them makes them. The licence is `crates/witty-screens-assets/fonts/OFL-Noto.txt`. |
| `vendor/winit-android`, a changed copy of [winit](https://github.com/rust-windowing/winit)'s crate for Android, by its contributors | Apache-2.0 | What was changed is at the top of its `README.md`; the licence is its `LICENSE`. |

Crates this repository depends on keep their own licences (see `Cargo.lock`).
