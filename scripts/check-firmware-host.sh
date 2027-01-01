#!/usr/bin/env bash
# Runs the real drivers, the real part libraries and the generated main program on
# this computer, against made-up parts on a made-up bus: pulls cables, plugs them
# in again, blocks the bus, and checks what a program would see. Needs g++ and curl.
# Takes about half a minute, plus a download the first time.
#
# Usage: scripts/check-firmware-host.sh <makey binary>
# LIBS names a folder with the libraries; they are fetched if they are not there.
set -euo pipefail
makey=$(realpath "$1")
here=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d); [ -n "${KEEP:-}" ] && echo "$work" || trap 'rm -rf "$work"' EXIT
libs=${LIBS:-$work/libs}; mkdir -p "$libs"

# GitHub repository, tag, and the name in firmware.rs; "-" for what those need.
while IFS='|' read -r repo tag name; do
  [ "$name" = - ] || grep -q "$name @ $tag\"" "$here/crates/makey-core/src/build/firmware.rs" ||
    { echo "$name is not at $tag in firmware.rs; change it here too" >&2; exit 1; }
  dir="$libs/$(basename "$repo")-$tag"
  [ -d "$dir" ] && continue
  mkdir -p "$dir.new"
  curl -sSfL --retry 3 "https://github.com/$repo/archive/refs/tags/$tag.tar.gz" | tar xz --strip-components=1 -C "$dir.new"
  mv "$dir.new" "$dir"
done <<'LIST'
adafruit/Adafruit_BusIO|1.17.4|-
adafruit/Adafruit_Sensor|1.2.0|-
adafruit/Adafruit-GFX-Library|2.0.1|-
Sensirion/arduino-core|0.7.3|-
adafruit/Adafruit_SSD1306|2.5.18|Adafruit SSD1306
adafruit/Adafruit_Seesaw|1.8.0|Adafruit seesaw Library
adafruit/Adafruit_VEML7700|2.1.6|Adafruit VEML7700 Library
adafruit/Adafruit_APDS9960|1.3.1|Adafruit APDS9960 Library
adafruit/Adafruit_VL53L1X|3.1.2|Adafruit VL53L1X
adafruit/Adafruit_LTR390|1.1.2|Adafruit LTR390 Library
adafruit/Adafruit_SHT4X|1.0.5|Adafruit SHT4x Library
Sensirion/arduino-i2c-scd4x|1.1.0|Sensirion I2C SCD4x
adafruit/RTClib|2.1.4|RTClib
adafruit/Adafruit_LSM6DS|4.7.4|Adafruit LSM6DS
adafruit/Adafruit_LIS3DH|1.3.0|Adafruit LIS3DH
adafruit/Adafruit_DRV2605_Library|1.2.4|Adafruit DRV2605 Library
LIST

# The button and the haptic driver are added by the test: 12 parts need too much power.
MAKEY_TOOLS_DIR=$work/none "$makey" --project-root "$work/all" new "Every part" --idea "Host test" \
  --with screen=oled-1.3 --with sun=light --with wave=gesture --with far=distance --with uv=uv --with air=climate \
  --with co2=co2 --with hour=clock --with move=motion --with tip=tilt --with dial=knob >/dev/null
MAKEY_TOOLS_DIR=$work/none "$makey" --project-root "$work/all" make --skip-case --skip-carrier >/dev/null 2>&1 || true
src="$work/all/firmware/src"
[ -f "$src/hardware.cpp" ] || { echo "makey wrote no firmware" >&2; exit 1; }

flags=(-std=gnu++17 -O1 -g -DESP32 -DARDUINO_ARCH_ESP32 -DARDUINO=10819 -I"$here/scripts/firmware-host" -I"$src" -I"$here/crates/makey-core/templates/fw")
while read -r dir; do flags+=(-I"$dir"); done < <(find "$libs" -name '*.h' -not -path '*/examples/*' -printf '%h\n' | sort -u)
files=()
for f in Adafruit_I2CDevice Adafruit_BusIO_Register Adafruit_GenericDevice Adafruit_SPIDevice Adafruit_Sensor \
  Adafruit_GFX Adafruit_SSD1306 Adafruit_seesaw Adafruit_VEML7700 Adafruit_APDS9960 Adafruit_VL53L1X vl53l1x_class \
  Adafruit_LTR390 Adafruit_SHT4x SensirionI2cScd4x SensirionI2CCommunication SensirionI2CTxFrame SensirionTxFrame \
  SensirionRxFrame SensirionCrc SensirionErrors RTClib RTC_DS3231 Adafruit_LSM6DS Adafruit_LSM6DSOX \
  Adafruit_LIS3DH Adafruit_DRV2605; do
  while read -r p; do files+=("$p"); done < <(find "$libs" -name "$f.cpp")
done
mkdir "$work/o"
(cd "$work/o" && printf '%s\n' "${files[@]}" | xargs -d '\n' -n 1 -P "${JOBS:-$(nproc)}" g++ "${flags[@]}" -w -c)
g++ "${flags[@]}" -Wall -Wno-format-truncation -Wno-overloaded-virtual -o "$work/test" "$here/scripts/firmware-host/test.cpp" "$src/hardware.cpp" "$work"/o/*.o
"$work/test" "$@"
