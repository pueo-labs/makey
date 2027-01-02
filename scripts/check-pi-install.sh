#!/usr/bin/env bash
# Runs a generated install.sh in a 64-bit Arm Debian 13 container with Raspberry
# Pi's package archive added, so apt, pip and every checksum are real. A container
# has no raspi-config, systemd or device tree, so those are stand-ins, and it has
# no pins at all. For maintainers and CI.
#
# Needs cargo, `scripts/setup-tools.sh pi`, podman or docker, and an Arm computer
# or qemu-aarch64 set up for containers.
#
# Usage: scripts/check-pi-install.sh
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
box=$(command -v podman || command -v docker) || { echo "install podman or docker" >&2; exit 1; }
cd "$here"

cat >"$work/build.json" <<'JSON'
{"name": "Install check", "idea": "Uses I2C, SPI and a plain pin.", "board": "pi-zero-2w", "copies": 3,
 "parts": [{"id": "screen", "part": "oled-1.3"}, {"id": "air", "part": "co2"},
           {"id": "press", "part": "button"}, {"id": "glow", "part": "leds", "count": 8}]}
JSON
cargo run --quiet -p makey-core --example pi_software -- "$work/build.json" "$work/project"
cp scripts/pi_install_inside.sh "$work/inside.sh"
chmod -R a+rX "$work"

"$box" run --rm --platform linux/arm64 --env MAKEY_THROWAWAY_CONTAINER=yes \
  -v "$work/inside.sh:/inside.sh:ro" -v "$work/project:/project:ro" \
  docker.io/arm64v8/debian:trixie bash /inside.sh
