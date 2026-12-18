# The host kit for views

Scripts that a host serves to every view, under `/api/kit/<file>`, so that a view can load them
with `<script src="/api/kit/hls.js">` (a view's `script-src` allows exactly this folder of the host
and its own files). Only vetted files are here: a view can't bring a script from anywhere else.

## hls.js

`hls.js` is hls.js **1.7.5**, the full minified build (`dist/hls.min.js` of the npm package, unchanged),
with its licence (Apache-2.0) in `hls.js.LICENSE`. The full build, not the light one, because views
need subtitles and alternate audio tracks.

- npm package `hls.js@1.7.5`, integrity
  `sha512-QeE7+eC4fQ5LoeUbfg86tf6M5Nr9LMPMtRCRN42SsKM7AAKGjNULFFlWfKlNZDtBbFBmwQ8VM/pKIcx7TvNE5g==`
- `hls.js` here: SHA-256 `99a4302fc2142d36c221ab34a88a0804efe1f4670b4420da8e2a712f4f77d85a`
- Size: 625 KB, 190 KB gzipped. A host may keep it compressed and serve it with
  `Content-Encoding: gzip` to a client that accepts it, so it costs its program about 190 KB.

It is pinned per SDK version: the SDK release names the exact hls.js version it ships, and a host
serves that one, so a view gets the same player code on every host that implements the same SDK
version. Nothing is downloaded at build or run time. To move to a new version, replace both files
from the npm package after checking its integrity, and update the lines above in the same commit.
No other third-party script goes in this folder without the same pin and licence.

## How a host serves it

- `GET /api/kit/<file>`: `Content-Type` by extension (`.js` and `.mjs` are `text/javascript`),
  `Cache-Control: public, max-age=31536000, immutable` (the URL changes with the SDK version's
  file, never the bytes under it), `X-Content-Type-Options: nosniff`, and
  `Access-Control-Allow-Origin: *`, since a view has no origin of its own.
- Only the files in this folder, by name: no folders, no `..`. `README.md` and licence files are not served.
