#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Builds the visualizer's core for a page (an ES module and its .wasm) into the folder given, by
# default target/witty-visualizer-wasm. WittyVisualizer's web package runs it.
#
# Needs: the wasm32-unknown-unknown target, and wasm-bindgen-cli at the version Cargo.lock has
# (cargo install wasm-bindgen-cli --version <it> --locked).
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
out=${1:-$root/target/witty-visualizer-wasm}
target=${CARGO_TARGET_DIR:-$root/target}

want=$(sed -n '/^name = "wasm-bindgen"$/{n;s/^version = "\(.*\)"$/\1/p;}' "$root/Cargo.lock")
have=$(wasm-bindgen --version 2>/dev/null | cut -d' ' -f2 || true)
if [ "$have" != "$want" ]; then
  echo "wasm-bindgen ${have:-is missing}; the package needs $want: cargo install wasm-bindgen-cli --version $want --locked" >&2
  exit 1
fi

cargo build --locked -p witty-visualizer-wasm --profile wasm --target wasm32-unknown-unknown --manifest-path "$root/Cargo.toml"
wasm-bindgen --target web --out-dir "$out" --out-name witty_visualizer "$target/wasm32-unknown-unknown/wasm/witty_visualizer_wasm.wasm"
echo "witty-visualizer-wasm: $(gzip -9c "$out/witty_visualizer_bg.wasm" | wc -c | tr -d ' ') bytes with gzip -9"
