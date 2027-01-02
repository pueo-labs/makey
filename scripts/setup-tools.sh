#!/usr/bin/env bash
# Installs the free tools `makey make` uses, without root, in one folder:
#   ~/.local/share/makey   (or $MAKEY_HOME)
# Delete that folder to uninstall. About 6 GB, most of it KiCad and the ESP32
# compiler. Linux x86-64. Needs: bash, curl, tar, uv (or Python 3.12) and podman.
#
#   scripts/setup-tools.sh            everything
#   scripts/setup-tools.sh cad pio    only the named parts
#                                     (cad, pio, qemu, pi, router, slicer, kicad)
set -euo pipefail

HOME_DIR="${MAKEY_HOME:-$HOME/.local/share/makey}"
BIN="$HOME_DIR/bin"
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
KICAD_IMAGE="docker.io/kicad/kicad:10.0"
SLICER_IMAGE="localhost/makey-slicer:1"
mkdir -p "$BIN" "$HOME_DIR/downloads"

say() { printf '\n== %s\n' "$*"; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }

case "$(uname -sm) $*" in
  "Linux x86_64 "* | "Linux aarch64 pi") ;;
  *) die "this script supports Linux x86-64 only, except for the pi part, which also runs on Arm" ;;
esac

# fetch URL SHA256 -> prints the local path, after checking the file
fetch() {
  local file="$HOME_DIR/downloads/${1##*/}"
  if ! echo "$2  $file" | sha256sum -c - >/dev/null 2>&1; then
    curl -fL --retry 3 -o "$file.part" "$1" >&2
    echo "$2  $file.part" | sha256sum -c - >&2 || die "checksum mismatch for $1"
    mv "$file.part" "$file"
  fi
  printf '%s' "$file"
}

shim() { cat >"$BIN/$1.new"; chmod +x "$BIN/$1.new"; mv "$BIN/$1.new" "$BIN/$1"; }

venv() { # venv NAME PYTHON PACKAGE==VERSION...
  local name="$1" py="$2"; shift 2
  if command -v uv >/dev/null; then
    [ -x "$HOME_DIR/$name/bin/python" ] || uv venv --quiet --seed --python "$py" "$HOME_DIR/$name"
    uv pip install --quiet --python "$HOME_DIR/$name/bin/python" "$@"
  else
    command -v "python$py" >/dev/null || die "install uv or Python $py"
    [ -x "$HOME_DIR/$name/bin/python" ] || "python$py" -m venv "$HOME_DIR/$name"
    "$HOME_DIR/$name/bin/python" -m pip install --quiet "$@"
  fi
}

install_cad() {
  venv cad 3.12 build123d==0.15.0
  shim cad-python <<EOF
#!/bin/sh
exec "$HOME_DIR/cad/bin/python" "\$@"
EOF
}

install_pio() {
  venv pio 3.12 platformio==6.2.0
  shim pio <<EOF
#!/bin/sh
export PLATFORMIO_CORE_DIR="$HOME_DIR/pio-core" PLATFORMIO_SETTING_ENABLE_TELEMETRY=no
export PLATFORMIO_BUILD_CACHE_DIR="$HOME_DIR/pio-cache"
export PLATFORMIO_SETTING_CHECK_PLATFORMIO_INTERVAL=3650
exec "$HOME_DIR/pio/bin/pio" "\$@"
EOF
}

install_qemu() {
  local rel=https://github.com/espressif/qemu/releases/download/esp-develop-9.2.2-20261109 f deb
  f="$(fetch "$rel/qemu-xtensa-softmmu-esp_develop_9.2.2_20261109-x86_64-linux-gnu.tar.xz" \
    fbc3bffa9fa71192847969a627a584aabe2e86d85bed4902a096ff06c2b8a815)"
  mkdir -p "$HOME_DIR/qemu"
  tar -xJf "$f" -C "$HOME_DIR/qemu" --strip-components=1
  # The same emulator for the chips with a RISC-V core.
  f="$(fetch "$rel/qemu-riscv32-softmmu-esp_develop_9.2.2_20261109-x86_64-linux-gnu.tar.xz" \
    afa59465495295b8aa4f804768983fa30b0bbf33d0f68a047f9caa436b9164c0)"
  tar -xJf "$f" -C "$HOME_DIR/qemu" --strip-components=1
  # The emulator needs libslirp, which many systems do not have.
  deb="$(fetch https://deb.debian.org/debian/pool/main/libs/libslirp/libslirp0_4.8.0-1+deb13u1_amd64.deb \
    6125698173f8be0d0de01ff897a0df3c5e50fb09f70238b26dd6574aaa0934e1)"
  (cd "$HOME_DIR/qemu" && ar p "$deb" data.tar.xz | tar -xJ --wildcards --strip-components=4 -C lib './usr/lib/x86_64-linux-gnu/libslirp*')
  shim qemu-esp <<EOF
#!/bin/sh
LD_LIBRARY_PATH="$HOME_DIR/qemu/lib" exec "$HOME_DIR/qemu/bin/qemu-system-xtensa" "\$@"
EOF
  shim qemu-esp-riscv <<EOF
#!/bin/sh
LD_LIBRARY_PATH="$HOME_DIR/qemu/lib" exec "$HOME_DIR/qemu/bin/qemu-system-riscv32" "\$@"
EOF
  "$BIN/qemu-esp" --version >/dev/null || die "the emulator does not start. If a library is missing above, install SDL2, pixman and GLib.
  Debian or Ubuntu: sudo apt install libsdl2-2.0-0 libpixman-1-0 libglib2.0-0"
}

# Runs Raspberry Pi programs with made-up readings. The same Python as Raspberry
# Pi OS, and the same Pillow as templates/pi/packages.json.
install_pi() {
  venv pi 3.13 pillow==13.0.0 pyflakes==4.1.0
  shim pi-python <<EOF
#!/bin/sh
exec "$HOME_DIR/pi/bin/python" "\$@"
EOF
  "$BIN/pi-python" -I -c "import PIL.Image, pyflakes.checker" || die "the Raspberry Pi test environment does not start"
}

install_router() {
  local f
  f="$(fetch https://github.com/freerouting/freerouting/releases/download/v2.6.0/freerouting-cli-2.6.0-linux-x64.tar.gz \
    dafccebde17577c6752e755eaba40504a6b37df03842b57be8b1bc9d17132445)"
  mkdir -p "$HOME_DIR/freerouting"
  tar -xzf "$f" -C "$HOME_DIR/freerouting"
  shim freerouting <<EOF
#!/bin/sh
exec "$HOME_DIR/freerouting/freerouting-cli" "\$@"
EOF
}

# Container tools see only the folder they are run in, and have no network.
container_shim() { # container_shim NAME IMAGE COMMAND
  shim "$1" <<EOF
#!/bin/sh
exec podman run --rm --init --network none --user 0 --security-opt label=disable \\
  -e HOME=/tmp -v "\$PWD":/w -w /w "$2" timeout 600 $3 "\$@"
EOF
}

need_podman() { command -v podman >/dev/null || die "install podman (rootless is fine)"; }

install_slicer() {
  need_podman
  podman image exists "$SLICER_IMAGE" || podman build -t "$SLICER_IMAGE" -f "$HERE/slicer.Containerfile" "$HERE"
  container_shim prusa-slicer "$SLICER_IMAGE" prusa-slicer
}

install_kicad() {
  need_podman
  podman image exists "$KICAD_IMAGE" || podman pull "$KICAD_IMAGE"
  container_shim kicad-cli "$KICAD_IMAGE" kicad-cli
  container_shim kicad-python "$KICAD_IMAGE" python3
}

[ $# -gt 0 ] || set -- cad pio qemu pi router slicer kicad
for part in "$@"; do
  case "$part" in
    cad|pio|qemu|pi|router|slicer|kicad) say "$part"; "install_$part" ;;
    *) die "unknown part '$part'" ;;
  esac
done
say "done. Tools are in $BIN"
