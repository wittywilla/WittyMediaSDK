#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
# Proves the generated models against every conformance fixture, for each language whose compiler
# is here: TypeScript type-checks, and Swift and Kotlin read and write back every document.
#
#   kit/sdui/gen/verify/verify.sh [ts] [swift] [kotlin]     (none named: all of them)
#
# TSC names a TypeScript compiler; Kotlin comes from KOTLIN_JARS, or from Gradle's cache. A language
# asked for by name must be there; with none named, one without a compiler is left out and said so.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
gen=$(dirname "$here")
fixtures=$(cd "$gen/../../../sdui/conform/fixtures" && pwd)
out=$(mktemp -d); trap 'rm -rf "$out"' EXIT
named=$#
[ $# -gt 0 ] || set -- ts swift kotlin
missing() { if [ "$named" -gt 0 ]; then echo "$1" >&2; exit 1; else echo "left out: $1"; fi; }

jar() { find "$HOME/.gradle/caches/modules-2" -name "$1-[0-9]*.jar" ! -name '*sources*' 2>/dev/null | sort -V | tail -1; }

for lang in "$@"; do
  case "$lang" in
    ts)
      tsc=${TSC:-$(command -v tsc || true)}
      if [ -z "$tsc" ]; then missing "ts: no tsc (set TSC)"; continue; fi
      "$tsc" --strict --noEmit --target es2022 --module esnext "$gen/document.ts" "$gen/module.ts"
      echo "ts: type-checks" ;;
    swift)
      if ! command -v swiftc >/dev/null; then missing "swift: no swiftc"; continue; fi
      swiftc -parse-as-library "$gen/SDUIModels.swift" "$here/roundtrip.swift" -o "$out/roundtrip"
      "$out/roundtrip" "$fixtures" ;;
    kotlin)
      if [ -z "${KOTLIN_JARS:-}" ]; then
        for j in kotlin-compiler-embeddable kotlin-stdlib kotlin-script-runtime kotlin-reflect kotlin-daemon-embeddable kotlinx-coroutines-core-jvm annotations kotlinx-serialization-core-jvm kotlinx-serialization-json-jvm; do
          p=$(jar "$j"); [ -n "$p" ] && KOTLIN_JARS="${KOTLIN_JARS:+$KOTLIN_JARS:}$p"
        done
      fi
      plugin=${KOTLIN_SERIALIZATION_PLUGIN:-$(jar kotlin-serialization-compiler-plugin-embeddable)}
      java=${JAVA_HOME:+$JAVA_HOME/bin/}java
      if [ -z "${KOTLIN_JARS:-}" ] || [ -z "$plugin" ] || ! "$java" -version >/dev/null 2>&1; then missing "kotlin: no compiler in Gradle's cache, or no Java"; continue; fi
      "$java" -cp "$KOTLIN_JARS" org.jetbrains.kotlin.cli.jvm.K2JVMCompiler -nowarn -no-stdlib -no-reflect \
        -cp "$KOTLIN_JARS" -Xplugin="$plugin" -d "$out/kotlin" "$gen/SduiModels.kt" "$here/Roundtrip.kt"
      "$java" -cp "$out/kotlin:$KOTLIN_JARS" RoundtripKt "$fixtures" ;;
    *) echo "no language $lang" >&2; exit 2 ;;
  esac
done
