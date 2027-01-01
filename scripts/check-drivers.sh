#!/usr/bin/env bash
# Compiles every part's driver for every controller, and runs each in the
# emulator. Needs `scripts/setup-tools.sh pio qemu`. Slow the first time.
#
# Usage: scripts/check-drivers.sh <makey binary> [controller...]
set -euo pipefail
makey=$(realpath "$1"); shift
boards=("$@"); [ ${#boards[@]} -gt 0 ] || boards=(feather-esp32-s3 feather-esp32-v2)
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
sets=(
  "screen=oled-1.3 light=light wave=gesture far=distance sun=uv air=climate"
  "co2=co2 hour=clock move=motion tip=tilt buzz=haptic press=button"
  "small=oled-0.96 dial=knob glow=leds:8 someone=presence beep=buzzer"
)
all=$("$makey" parts --json | python3 -c 'import json,sys; print(*sorted(p["part"] for p in json.load(sys.stdin)["parts"]))')
used=$(printf '%s\n' ${sets[@]} | sed 's/.*=//; s/:.*//' | sort | xargs)
[ "$all" = "$used" ] || { echo "sets do not cover every part: $all / $used" >&2; exit 1; }
failed=0
for board in "${boards[@]}"; do
  for i in "${!sets[@]}"; do
    dir="$work/$board-$i"; with=()
    for p in ${sets[$i]}; do with+=(--with "$p"); done
    "$makey" --project-root "$dir" new "Driver check $i" --idea "Every driver" "${with[@]}" >/dev/null
    python3 -c 'import json,sys; p=sys.argv[1]; d=json.load(open(p)); d["board"]=sys.argv[2]; json.dump(d, open(p,"w"))' "$dir/makey.build.json" "$board"
    "$makey" --project-root "$dir" make --skip-case --skip-carrier >/dev/null 2>"$dir/err" || true
    [ -f "$dir/build/report.json" ] || { echo "FAIL $board: ${sets[$i]}"; cat "$dir/err"; failed=1; continue; }
    python3 - "$dir/build/report.json" "$board: ${sets[$i]}" <<'PY' || failed=1
import json, sys
checks = {c["id"]: c for c in json.load(open(sys.argv[1]))["checks"]}
bad = [c for k, c in checks.items() if k.startswith("firmware") and c["status"] != "pass"]
print("FAIL" if bad else "ok  ", sys.argv[2])
for c in bad:
    print("    ", c["status"], c["summary"], *c.get("details", []), sep="\n     ")
sys.exit(bool(bad))
PY
  done
done
exit $failed
