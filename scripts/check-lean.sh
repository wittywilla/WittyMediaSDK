#!/usr/bin/env bash
# What a server and a module link. Two kinds of rule:
#
# - Layering, which fails: a runtime never links the generator, and the server never links the
#   module's runtime.
# - Weight, which only reports (a notice in CI, never a failure): crates left out because a lighter
#   one does the same job. Size is measured and said, never a reason to drop a feature; a crate a
#   feature needs is welcome.
#
# Each crate's normal (non-dev, non-build) tree is searched. The weight list:
#
#   h2                                                  HTTP/2: everything here speaks HTTP/1
#   serde_path_to_error                                 only axum's Json and Query pull it; `witty` has its own
#   tracing-subscriber                                  a module logs one line of JSON itself
#   zopfli, bumpalo, libz-rs-sys, zlib-rs               zip deflates with flate2's miniz_oxide only
#   pkcs8, pem-rfc7468                                  keys are 32 raw bytes in base64, never PEM
#   a second copy of rand or sha1                       (getrandom has two: tungstenite's rand uses 0.3, zip and tempfile 0.4)
set -euo pipefail
cd "$(dirname "$0")/.."

# The crates a server links, the one a module links, and those an app may link. A module made by
# `witty new` depends on `witty` alone, so its tree is `witty`'s. An app (a player, say) may link
# `witty-credits` from a build script or an xtask, so it stays at serde and serde_json.
server_crates=(witty-hostkit witty-host witty-manifest witty-schemas witty-api witty-doc)
# The crates a server links (and an app that embeds a module: witty-host and witty-viewhost), and
# the one a module links. A module made by `witty new` depends on `witty` alone, so its tree is
# `witty`'s.
server_crates=(witty-hostkit witty-host witty-viewhost witty-manifest witty-schemas witty-api witty-doc)
module_crates=(witty)
layering='^(witty-gen) '
heavy='^(h2|serde_path_to_error|tracing-subscriber|zopfli|bumpalo|libz-rs-sys|zlib-rs|pkcs8|pem-rfc7468) '
app_crates=(witty-credits)
# The server links `witty-api` for the wire, never `witty` (the module runtime) or its tower-http.
server_only_banned='^(witty|tower-http) '

fail=0
for c in "${server_crates[@]}" "${module_crates[@]}" "${app_crates[@]}"; do
  tree="$(cargo tree --locked -e normal -p "$c" --prefix none --no-dedupe 2>&1)" || { echo "$tree"; exit 1; }
  found="$(printf '%s\n' "$tree" | sed 's/ (\*)$//' | sort -u | grep -E "$layering" || true)"
  if [ -n "$found" ]; then
    echo "::error::$c links a tool, not a runtime:"
    printf '%s\n' "$found"
    fail=1
  fi
  found="$(printf '%s\n' "$tree" | sed 's/ (\*)$//' | sort -u | grep -E "$heavy" || true)"
  if [ -n "$found" ]; then
    echo "::notice::$c links a crate a lighter one could replace (reported, not a failure):"
    printf '%s\n' "$found"
  fi
done

# An app's crates link no other crate of the SDK: witty-credits stays at serde and serde_json.
for c in "${app_crates[@]}"; do
  found="$(cargo tree --locked -e normal -p "$c" --prefix none | sed 's/ (\*)$//' | sort -u | awk '{print $1}' | grep -E '^witty' | grep -vx "$c" || true)"
  if [ -n "$found" ]; then
    echo "::error::$c links a crate of the SDK:"
    printf '%s\n' "$found"
    fail=1
  fi
done

# The server must not link the module's runtime, nor what only it needs.
for c in witty-hostkit witty-host witty-viewhost; do
  found="$(cargo tree --locked -e normal -p "$c" --prefix none | sed 's/ (\*)$//' | sort -u | grep -E "$server_only_banned" || true)"
  if [ -n "$found" ]; then
    echo "::error::$c links a module's runtime:"
    printf '%s\n' "$found"
    fail=1
  fi
done

# Each of these is in the tree once: one version of it.
for c in witty-hostkit witty-host; do
  found="$(cargo tree --locked -e normal -p "$c" --prefix none | sed 's/ (\*)$//; s/ (proc-macro)$//' | sort -u | awk '{n[$1]++} END {for (k in n) if (n[k] > 1) print k}' | grep -E '^(rand|rand_core|sha1|tungstenite|flate2|miniz_oxide)$' || true)"
  if [ -n "$found" ]; then
    echo "::notice::$c links two versions of one of these (reported, not a failure):"
    printf '%s\n' "$found"
  fi
done
exit "$fail"
