#!/usr/bin/env bash
# The one switch-over of the project's signing key, for the owner to run once, on their own machine,
# when the server's release signing and the catalogue's `witty catalog sign` are both on Rust.
#
# It converts the project's PEM key into the one-line form witty reads now. It is the same key, so
# every public key, and every store's trust in it, stays as it is. Then, asking before each change:
#   - every module repository gets it as WITTY_KEY in its release environment, and loses its old
#     WMS_SIGNING_KEY there;
#   - WittyMediaServer (a repository secret) and WittyModuleCatalog (its release environment) get it
#     as WMS_SIGNING_KEY, the name their workflows read.
#
# Nothing reads a secret from GitHub (it can't be read back): the key comes from your own PEM file,
# and goes nowhere but `gh secret set`.
#
#   scripts/convert-witty-keys.sh               shows what it would change
#   scripts/convert-witty-keys.sh <pem-file>    makes the changes, asking before each
#
# Needs: bash, gh (signed in as the owner), and witty from WittyModule's sdk/witty-0.10 or later.
# Delete this script, with `witty key convert`, once it has run.
set -euo pipefail

owner="${WITTY_OWNER:-wittywilla}"
# Not modules: they keep the secret's name and place.
others=(WittyMediaServer WittyModuleCatalog)

is_other() {
  local o
  for o in "${others[@]}"; do [ "$o" = "$1" ] && return 0; done
  return 1
}

# Every place that holds the old key: repo|environment|secret, the environment blank for a
# repository secret. gh gives secret names only, never their values.
places=()
while read -r repo; do
  for env in $(gh api "repos/$owner/$repo/environments" --jq '.environments[].name' 2>/dev/null || true); do
    for s in $(gh api "repos/$owner/$repo/environments/$env/secrets" --jq '.secrets[].name' 2>/dev/null || true); do
      [ "$s" = WMS_SIGNING_KEY ] && places+=("$repo|$env|$s")
    done
  done
  for s in $(gh api "repos/$owner/$repo/actions/secrets" --jq '.secrets[].name' 2>/dev/null || true); do
    [ "$s" = WMS_SIGNING_KEY ] && places+=("$repo||$s")
  done
done < <(gh repo list "$owner" --no-archived --limit 400 --json name --jq '.[].name' | sort)

where() { echo "$owner/$1${2:+ (environment $2)}"; }

echo "The old key is in:"
for p in "${places[@]}"; do
  IFS='|' read -r repo env _ <<<"$p"
  if is_other "$repo"; then
    echo "  $(where "$repo" "$env"): WMS_SIGNING_KEY is replaced by the converted key"
  else
    echo "  $(where "$repo" "$env"): WITTY_KEY is set to the converted key, then WMS_SIGNING_KEY is deleted"
  fi
done

[ $# -ge 1 ] || { echo; echo "Run again with the project's PEM key file to make these changes."; exit 0; }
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

set_secret() { # name repo env
  if [ -n "$3" ]; then
    gh secret set "$1" -R "$owner/$2" --env "$3" < "$dir/witty.key"
  else
    gh secret set "$1" -R "$owner/$2" < "$dir/witty.key"
  fi
}

for p in "${places[@]}"; do
  IFS='|' read -r repo env _ <<<"$p"
  if is_other "$repo"; then
    read -r -p "Replace WMS_SIGNING_KEY in $(where "$repo" "$env")? [y/N] " yes
    [ "$yes" = y ] && set_secret WMS_SIGNING_KEY "$repo" "$env"
    continue
  fi
  read -r -p "Set WITTY_KEY in $(where "$repo" "$env")? [y/N] " yes
  [ "$yes" = y ] || continue
  set_secret WITTY_KEY "$repo" "$env"
  read -r -p "Delete the old WMS_SIGNING_KEY there? [y/N] " yes
  if [ "$yes" = y ]; then
    if [ -n "$env" ]; then
      gh secret delete WMS_SIGNING_KEY -R "$owner/$repo" --env "$env"
    else
      gh secret delete WMS_SIGNING_KEY -R "$owner/$repo"
    fi
  fi
done
echo "Done. Every release run now signs with the same key, in its new form."
