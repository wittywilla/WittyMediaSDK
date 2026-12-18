# The host kit for views

Scripts that a host serves to every view, under `/api/kit/<file>`, so that a view can load them
with `<script src="/api/kit/hls.js">` (a view's `script-src` allows exactly this folder of the host
and its own files). Only vetted files are here: a view can't bring a script from anywhere else.

## hls.js

`hls.js` is to be **vendored here**, as `hls.js` (the minified build, unchanged), together with its
licence (`hls.js.LICENSE`). It is pinned per SDK version: the SDK release names the exact hls.js
version it ships, and a host serves that one, so a view gets the same player code on every host
that implements the same SDK version. Nothing is downloaded at build or run time, and no other
third-party script goes in this folder without the same pin and licence.

Until the file is added, `/api/kit/hls.js` answers 404.

## How a host serves it

- `GET /api/kit/<file>`: `Content-Type` by extension (`.js` and `.mjs` are `text/javascript`),
  `Cache-Control: public, max-age=31536000, immutable` (the URL changes with the SDK version's
  file, never the bytes under it), `X-Content-Type-Options: nosniff`, and
  `Access-Control-Allow-Origin: *`, since a view has no origin of its own.
- Only the files in this folder, by name: no folders, no `..`. `README.md` and licence files are not served.
