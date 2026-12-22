#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Builds the browser's frame: a package for a page (ES module and .wasm) in the folder given, by
# default target/witty-screens-wasm. With --golden after it, it also has Frame.golden and
# goldenDocument, for writing the layouts of the golden frames; that package is for tests only, and
# isn't measured. It says what the package weighs, with gzip -9, next to `frame.wasmGzipBytes` in
# schemas/sdui/9/budgets.json: a size is reported, never a failure.
#
# Needs: the wasm32-unknown-unknown target, and wasm-bindgen-cli at the version Cargo.lock has
# (cargo install wasm-bindgen-cli --version <it> --locked).
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
out=${1:-$root/target/witty-screens-wasm}
features=
[ "${2:-}" = --golden ] && features="--features golden"
target=${CARGO_TARGET_DIR:-$root/target}

want=$(sed -n '/^name = "wasm-bindgen"$/{n;s/^version = "\(.*\)"$/\1/p;}' "$root/Cargo.lock")
have=$(wasm-bindgen --version 2>/dev/null | cut -d' ' -f2 || true)
if [ "$have" != "$want" ]; then
  echo "wasm-bindgen ${have:-is missing}; the package needs $want: cargo install wasm-bindgen-cli --version $want --locked" >&2
  exit 1
fi

cargo build --locked -p witty-screens-wasm $features --profile wasm --target wasm32-unknown-unknown --manifest-path "$root/Cargo.toml"
# The names of its functions are for whoever measures it: --keep-names, after the folder.
names=--remove-name-section
[ "${2:-}" = --keep-names ] && names=
wasm-bindgen --target web $names --out-dir "$out" --out-name witty_screens "$target/wasm32-unknown-unknown/wasm/witty_screens_wasm.wasm"

[ -n "$features" ] && exit 0
budget=$(sed -n 's/^ *"wasmGzipBytes": *\([0-9]*\).*/\1/p' "$root/schemas/sdui/9/budgets.json")
size=$(gzip -9c "$out/witty_screens_bg.wasm" | wc -c | tr -d ' ')
echo "witty-screens-wasm: $size bytes with gzip -9 (budgets.json expects about $budget)"
[ "$size" -le "$budget" ] || echo "::notice::The browser's frame weighs more than budgets.json expects: $size bytes, $budget expected."
exit 0
