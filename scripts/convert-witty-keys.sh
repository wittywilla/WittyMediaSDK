#!/usr/bin/env bash
# For the owner, once, on their own machine: moves every repository's WITTY_KEY secret from the old
# PEM form to the one-line form witty reads now. It is the same key, so every public key, and every
# store's trust in it, stays as it is.
#
# Nothing here reads a secret from GitHub (it can't be read back). The key comes from your own PEM
# file, which this script never prints or sends anywhere but `gh secret set`.
#
#   scripts/convert-witty-keys.sh                 lists the repositories that have the secret
#   scripts/convert-witty-keys.sh <pem-file>      converts the key in <pem-file>, then asks, for each
#                                                 of those repositories, whether to set it there
#
# WITTY_SECRET picks the secret (WITTY_KEY by default). WMS_SIGNING_KEY (the catalogue's and the
# server release's key) moves only once the workflow that uses it signs with witty, not with the
# old Go tools, which read only the PEM form.
#
# Needs: gh (signed in as the owner), and witty from WittyModule's sdk/witty-0.10 or later.
# Delete this script, with `witty key convert`, once every key is moved.
set -euo pipefail

owner="${WITTY_OWNER:-wittywilla}"
secret="${WITTY_SECRET:-WITTY_KEY}"

# Which repositories have the secret, and where: in one of their environments or the repository
# itself. gh shows secret names only, never their values.
repos=()
while read -r repo; do
  envs="$(gh api "repos/$owner/$repo/environments" --jq '.environments[].name' 2>/dev/null || true)"
  for env in $envs ""; do
    if [ -n "$env" ]; then
      names="$(gh secret list -R "$owner/$repo" --env "$env" 2>/dev/null | cut -f1 || true)"
    else
      names="$(gh secret list -R "$owner/$repo" 2>/dev/null | cut -f1 || true)"
    fi
    if grep -qx "$secret" <<<"$names"; then
      repos+=("$repo|$env")
    fi
  done
done < <(gh repo list "$owner" --no-archived --limit 400 --json name --jq '.[].name' | sort)

if [ ${#repos[@]} -eq 0 ]; then
  echo "No repository of $owner has a $secret secret."
  exit 0
fi
echo "Repositories with a $secret secret:"
for r in "${repos[@]}"; do
  repo="${r%%|*}" env="${r#*|}"
  echo "  $owner/$repo${env:+ (environment $env)}"
done

[ $# -ge 1 ] || { echo; echo "Run again with your PEM key file to convert and set it."; exit 0; }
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

for r in "${repos[@]}"; do
  repo="${r%%|*}" env="${r#*|}"
  read -r -p "Set $secret in $owner/$repo${env:+ (environment $env)}? [y/N] " yes
  [ "$yes" = y ] || continue
  if [ -n "$env" ]; then
    gh secret set "$secret" -R "$owner/$repo" --env "$env" < "$dir/witty.key"
  else
    gh secret set "$secret" -R "$owner/$repo" < "$dir/witty.key"
  fi
done
echo "Done. A release run in each repository now signs with the same key."
