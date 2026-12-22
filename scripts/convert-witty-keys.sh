#!/usr/bin/env bash
# The one switch-over of the project's signing key, for the owner to run once, on their own machine,
# when the server's release signing and the catalogue's `witty catalog sign` are both on Rust.
#
# It converts the project's PEM key into the one-line form witty reads now. It is the same key, so
# every public key, and every store's trust in it, stays as it is. Then, asking before each change:
#   - every repository that releases a module gets a release environment if it has none, and the
#     key as WITTY_KEY there; an old WMS_SIGNING_KEY in its environments is then deleted;
#   - WittyMediaServer (a repository secret) and WittyModuleCatalog (its release environment) get it
#     as WMS_SIGNING_KEY, the name their workflows read.
#
# A repository releases a module when it has witty.json on rust-0.10, alpha or main, holds the old
# key in an environment, or is in MODULES_TOO below (a module whose port hasn't its witty.json yet).
#
# Nothing reads a secret from GitHub (it can't be read back): the key comes from your own PEM file,
# and goes nowhere but `gh secret set`.
#
#   scripts/convert-witty-keys.sh               shows what it would change, and changes nothing
#   scripts/convert-witty-keys.sh <pem-file>    makes the changes, asking before each
#
# Needs: bash, gh (signed in as the owner), and witty from WittyModule's sdk/witty-0.10 or later.
# Delete this script, with `witty key convert`, once it has run.
set -euo pipefail

owner="${WITTY_OWNER:-wittywilla}"
# Not modules: they keep the secret's name and place.
others=(WittyMediaServer WittyModuleCatalog)
# Modules that can't be told apart yet by a witty.json or the old key.
MODULES_TOO=(WittyRelay)

has() { # word list...
  local w="$1" x
  shift
  for x in "$@"; do [ "$x" = "$w" ] && return 0; done
  return 1
}

envs_of() { gh api "repos/$owner/$1/environments" --jq '.environments[].name' 2>/dev/null || true; }
env_secrets() { gh api "repos/$owner/$1/environments/$2/secrets" --jq '.secrets[].name' 2>/dev/null || true; }
repo_secrets() { gh api "repos/$owner/$1/actions/secrets" --jq '.secrets[].name' 2>/dev/null || true; }
has_manifest() {
  local b
  for b in rust-0.10 alpha main; do
    gh api "repos/$owner/$1/contents/witty.json?ref=$b" --silent 2>/dev/null && return 0
  done
  return 1
}

# What to do, one line each: kind|repo|env
#   other  - replace WMS_SIGNING_KEY at repo/env ("" env: a repository secret)
#   module - make the release environment if missing, set WITTY_KEY there
#   old    - delete WMS_SIGNING_KEY at repo/env, after the module's WITTY_KEY is set
plan=()
while read -r repo; do
  envs=($(envs_of "$repo"))
  old=()
  for env in "${envs[@]+"${envs[@]}"}"; do
    if has WMS_SIGNING_KEY $(env_secrets "$repo" "$env"); then old+=("$env"); fi
  done
  if has "$repo" "${others[@]}"; then
    for env in "${old[@]+"${old[@]}"}"; do plan+=("other|$repo|$env"); done
    if has WMS_SIGNING_KEY $(repo_secrets "$repo"); then plan+=("other|$repo|"); fi
    continue
  fi
  if [ ${#old[@]} -gt 0 ] || has "$repo" "${MODULES_TOO[@]}" || has_manifest "$repo"; then
    plan+=("module|$repo|release")
    for env in "${old[@]+"${old[@]}"}"; do plan+=("old|$repo|$env"); done
  fi
done < <(gh repo list "$owner" --no-archived --limit 400 --json name --jq '.[].name' | sort)

where() { echo "$owner/$1${2:+ (environment $2)}"; }

echo "What the switch-over changes:"
for p in "${plan[@]}"; do
  IFS='|' read -r kind repo env <<<"$p"
  case "$kind" in
    other) echo "  $(where "$repo" "$env"): WMS_SIGNING_KEY is replaced by the converted key" ;;
    module)
      if has release $(envs_of "$repo"); then
        echo "  $(where "$repo" release): WITTY_KEY is set"
      else
        echo "  $(where "$repo" release): the environment is made, and WITTY_KEY set"
      fi ;;
    old) echo "  $(where "$repo" "$env"): the old WMS_SIGNING_KEY is deleted" ;;
  esac
done

[ $# -ge 1 ] || { echo; echo "Nothing was changed. Run again with the project's PEM key file to make these changes."; exit 0; }
pem="$1"
[ -f "$pem" ] || { echo "$pem isn't a file" >&2; exit 1; }

dir="$(mktemp -d)"
trap 'rm -rf "$dir"' EXIT
chmod 700 "$dir"
witty key convert "$pem" "$dir/witty.key"
echo
echo "Keep a copy of the converted key with the PEM one: $dir is removed when this ends."
read -r -p "Copy it somewhere safe now? Path, or Enter to skip: " keep
if [ -n "$keep" ]; then
  (umask 077; cp "$dir/witty.key" "$keep")
fi

ask() { local yes; read -r -p "$1 [y/N] " yes; [ "$yes" = y ]; }
set_secret() { # name repo env
  if [ -n "$3" ]; then
    gh secret set "$1" -R "$owner/$2" --env "$3" < "$dir/witty.key"
  else
    gh secret set "$1" -R "$owner/$2" < "$dir/witty.key"
  fi
}

done_modules=()
for p in "${plan[@]}"; do
  IFS='|' read -r kind repo env <<<"$p"
  case "$kind" in
    other)
      if ask "Replace WMS_SIGNING_KEY in $(where "$repo" "$env")?"; then set_secret WMS_SIGNING_KEY "$repo" "$env"; fi ;;
    module)
      if ! has release $(envs_of "$repo"); then
        ask "Make the release environment in $owner/$repo?" || continue
        gh api -X PUT "repos/$owner/$repo/environments/release" --silent
        echo "  Made. Give it a required reviewer in the repository's settings, as docs/RELEASING.md says."
      fi
      if ask "Set WITTY_KEY in $(where "$repo" release)?"; then
        set_secret WITTY_KEY "$repo" release
        done_modules+=("$repo")
      fi ;;
    old)
      # Only once the module has the key in its new form.
      has "$repo" "${done_modules[@]+"${done_modules[@]}"}" || continue
      if ask "Delete the old WMS_SIGNING_KEY in $(where "$repo" "$env")?"; then
        gh secret delete WMS_SIGNING_KEY -R "$owner/$repo" --env "$env"
      fi ;;
  esac
done
echo "Done. Every release run now signs with the same key, in its new form."
