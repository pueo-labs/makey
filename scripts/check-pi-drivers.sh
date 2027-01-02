#!/usr/bin/env bash
# Runs every real Raspberry Pi driver, with the real libraries, against fake
# chips. Also installs the exact packages a Pi would get, without running them.
# For maintainers and CI: it downloads about 20 MB. Needs uv, cargo, and
# `scripts/setup-tools.sh pi`. No Raspberry Pi is involved.
#
# Usage: scripts/check-pi-drivers.sh
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
export XDG_STATE_HOME="$work/state" PYTHONDONTWRITEBYTECODE=1
mkdir -p "$XDG_STATE_HOME"
sets=(
  "pi-5 screen=oled-1.3 light=light wave=gesture far=distance sun=uv air=climate"
  "pi-zero-2w gas=co2 hour=clock move=motion tip=tilt buzz=haptic press=button"
  "pi-zero-2w small=oled-0.96 dial=knob glow=leds:8 someone=presence beep=buzzer"
)
cd "$here"
all=$(python3 -c 'import json; print(*sorted(p["id"] for p in json.load(open("crates/makey-core/data/parts.json"))["parts"]))')
used=$(printf '%s\n' ${sets[@]} | grep = | sed 's/.*=//; s/:.*//' | sort | xargs)
[ "$all" = "$used" ] || { echo "sets do not cover every part: $all / $used" >&2; exit 1; }

echo "== programs from makey, checked and run with made-up readings"
cargo build --quiet -p makey-core --example pi_software
maker="$(cargo metadata --format-version 1 --no-deps | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')/debug/examples/pi_software"
for i in "${!sets[@]}"; do
  python3 - "$work/$i.json" ${sets[$i]} <<'PY'
import json, sys
out, board, *parts = sys.argv[1:]
rows = []
for p in parts:
    name, part = p.split("=")
    part, _, count = part.partition(":")
    rows.append({"id": name, "part": part, **({"count": int(count)} if count else {})})
json.dump({"name": "Driver check", "idea": "Every driver", "board": board, "parts": rows}, open(out, "w"))
PY
  "$maker" "$work/$i.json" "$work/$i"
  cat "$work/$i/software/requirements.txt" >>"$work/all.txt"
done

echo "== the same packages a Pi gets: 64-bit Arm, Python 3.13, ready-built, checksums"
for i in "${!sets[@]}"; do
  uv pip install --quiet --target "$work/arm$i" --python 3.13 --python-version 3.13 \
    --python-platform aarch64-manylinux_2_39 --only-binary :all: --require-hashes \
    -r "$work/$i/software/requirements.txt"
  echo "ok   set $i: $(ls -d "$work/arm$i"/*.dist-info | wc -l) packages"
done

echo "== real drivers and libraries, fake chips"
uv venv --quiet --python 3.13 "$work/venv"
py="$work/venv/bin/python"
python3 - "$work/all.txt" <<'PY' >"$work/once.txt"
import sys
text = "\n".join(l for l in open(sys.argv[1]).read().splitlines() if not l.startswith("#"))
blocks = text.replace(" \\\n", " ").splitlines()
print("\n".join(sorted(set(blocks))))
PY
uv pip install --quiet --python "$py" --only-binary :all: --require-hashes -r "$work/once.txt"
"$py" scripts/pi_driver_check.py packages
"$py" scripts/pi_driver_check.py drivers
for i in "${!sets[@]}"; do
  board=${sets[$i]%% *}
  for state in present absent; do
    "$py" scripts/pi_driver_check.py program "$work/$i/software" "$state" "$board"
  done
done
echo "== all good"
