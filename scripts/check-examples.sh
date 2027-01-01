#!/usr/bin/env bash
# Builds every example with the real tools. Fails unless every check passes.
# Needs `scripts/setup-tools.sh`.   Usage: scripts/check-examples.sh <makey binary>
set -euo pipefail
makey=$(realpath "$1")
here=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
failed=0
for dir in "$here"/examples/*/; do
  name=$(basename "$dir")
  mkdir -p "$work/$name/firmware/src"
  cp "$dir/makey.build.json" "$work/$name/"
  cp "$dir/firmware/src/app.cpp" "$work/$name/firmware/src/"
  echo "== $name"
  "$makey" --project-root "$work/$name" make || failed=1
  [ -z "${KEEP:-}" ] || cp -r "$work/$name" "$KEEP/"
done
exit $failed
