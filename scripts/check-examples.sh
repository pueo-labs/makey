#!/usr/bin/env bash
# Builds every example with the real tools. Fails unless every check passes.
# Needs `scripts/setup-tools.sh`.   Usage: scripts/check-examples.sh <makey binary> [example...]
set -euo pipefail
makey=$(realpath "$1"); shift
here=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
failed=0
[ $# -gt 0 ] || set -- $(cd "$here/examples" && ls -d */ | tr -d /)
for name in "$@"; do
  dir="$here/examples/$name"
  mkdir -p "$work/$name"
  # Only files that belong to the example, not generated leftovers.
  (cd "$dir" && git ls-files -co --exclude-standard | xargs cp --parents -t "$work/$name")
  echo "== $name"
  "$makey" --project-root "$work/$name" make || failed=1
  [ -z "${KEEP:-}" ] || cp -r "$work/$name" "$KEEP/"
done
exit $failed
