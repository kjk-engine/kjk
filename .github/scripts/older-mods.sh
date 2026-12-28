#!/usr/bin/env bash
# Checks the sample mods of older releases with the program of this release. A change of the mod
# interface that breaks the mods of players is found this way before the release.
#
#   older-mods.sh KJK [MOST]
#
# KJK is the program. MOST is how many releases it goes back, and 5 when it is left out. Each mod
# is built from the source of its own release, so its code has the mod interface of that release.
# The script ends with an error when a mod cannot be built or when `kjk mod check` refuses it.
set -uo pipefail

kjk=$(realpath "$1")
most=${2:-5}
older=$(mktemp -d)
releases=0
failed=()

for tag in $(git tag --list 'v*' --sort=-v:refname | grep -v -- -); do
  if [ "$tag" = "${GITHUB_REF_NAME:-}" ]; then
    continue
  fi
  if [ "$releases" -ge "$most" ] || [ -z "$(git ls-tree --name-only "$tag" samples/mods/)" ]; then
    break
  fi
  releases=$((releases + 1))
  if ! git worktree add --detach --quiet "$older/$tag" "$tag"; then
    failed+=("$tag")
    continue
  fi
  for mod in "$older/$tag"/samples/mods/*/; do
    name="$tag $(basename "$mod")"
    echo "== $name"
    if grep -qE '^\[(view_)?wasm\]' "$mod/mod.toml" && ! "$kjk" mod build "$mod"; then
      failed+=("$name (build)")
    elif ! "$kjk" mod check "$mod"; then
      failed+=("$name (check)")
    fi
  done
  git worktree remove --force "$older/$tag"
done

if [ "$releases" -eq 0 ]; then
  echo "No older release has sample mods. Was the history of the repository fetched?"
  exit 1
fi
if [ "${#failed[@]}" -gt 0 ]; then
  echo "These mods of older releases do not work any more:"
  printf '  %s\n' "${failed[@]}"
  exit 1
fi
echo "All sample mods of $releases older releases work."
