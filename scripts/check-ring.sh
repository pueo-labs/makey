#!/usr/bin/env bash
# Tests the Radio Ring example without hardware. Needs g++. Takes a few seconds.
#   1. The turn-taking, with 12 boards whose clocks disagree: restarts, lost
#      packets, a second ring, two boards with one number, forged packets.
#   2. With a SeeFi program too: SeeFi must find a make-believe person in the
#      recording, skip the warnings for people in it, and find the
#      person in the emulator's output too if `makey make` left one.
#
# Usage: scripts/check-ring.sh [seefi binary]
# RING_LOG names the emulator output if it is not in examples/radio-ring/build.
set -euo pipefail
cd "$(dirname "$0")/../examples/radio-ring"
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
g++ -std=c++17 -O2 -Wall -Wextra -Werror -o "$work/ring_test" firmware/test/ring_test.cpp
"$work/ring_test" "$work/ring.csv" "$work/truth.csv"
[ $# -gt 0 ] || exit 0
seefi=$(realpath "$1")

out=$("$seefi" rti-accuracy --source-file "$work/ring.csv" --truth "$work/truth.csv" --room room.json --cal-samples 50)
echo "$out"
# SeeFi marks a replay as a rehearsal, so read the numbers instead of a verdict.
grep -q "malformed lines 0" <<<"$out"
[ "$(grep -c ' 0 missed' <<<"$out")" = 2 ]
awk '/RMSE/ { n++; if ($3 > 0.25) bad = 1 } END { exit bad || n != 2 }' <<<"$out"
echo "ok   SeeFi reads the ring and finds the person at all three places"

log=${RING_LOG:-build/firmware/emulator.log}
[ -f "$log" ] || exit 0
# The emulator was stopped in the middle of a line, so the last one may be cut short.
sed '$d' "$log" | grep -E '^[0-9]+,[0-9]+,[0-9]+,-[0-9]+' | tr -d '\r' >"$work/chip.csv"
out=$("$seefi" live-rti --source-file "$work/chip.csv" --room room.json --cal-samples 30)
echo "$out"
grep -q "calibrated=66/66" <<<"$out" && grep -q "hotspot #1: (-1\.[0-4]" <<<"$out"
echo "ok   SeeFi reads what the emulated chip printed"
