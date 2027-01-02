#!/usr/bin/env python3
"""Chooses the exact Python packages for the Raspberry Pi drivers and writes
crates/makey-core/templates/pi/packages.json. For maintainers; needs uv and the
network. Afterwards run scripts/check-pi-drivers.sh.

    python3 scripts/pi-lock.py

Only ready-built packages are accepted, for Raspberry Pi OS (Debian 13, Python
3.13, 64-bit). The x86-64 files are listed too, so the same file works in tests.
lgpio and spidev are not here: they have no ready-built package for that Python,
and Raspberry Pi OS supplies both (python3-lgpio, python3-spidev).
"""
import datetime
import json
import pathlib
import re
import subprocess
import urllib.request

WANTED = [
    "adafruit-circuitpython-apds9960", "adafruit-circuitpython-drv2605",
    "adafruit-circuitpython-ds3231", "adafruit-circuitpython-lis3dh",
    "adafruit-circuitpython-lsm6ds", "adafruit-circuitpython-ltr390",
    "adafruit-circuitpython-scd4x", "adafruit-circuitpython-seesaw",
    "adafruit-circuitpython-sht4x", "adafruit-circuitpython-ssd1306",
    "adafruit-circuitpython-veml7700", "adafruit-circuitpython-vl53l1x",
    "gpiozero", "pillow", "smbus2",
]
OUT = pathlib.Path(__file__).parent.parent / "crates/makey-core/templates/pi/packages.json"
FITS = re.compile(r"(py3-none-any|cp313-cp313-manylinux[\w.]*_(aarch64|x86_64))\.whl$")


def main():
    # A harmful release is usually found within days, so never take a fresh one.
    week_ago = (datetime.datetime.now(datetime.timezone.utc) - datetime.timedelta(days=7)).strftime("%Y-%m-%dT00:00:00Z")
    plan = subprocess.run(
        ["uv", "pip", "compile", "-", "--quiet", "--no-header", "--python-version", "3.13",
         "--python-platform", "aarch64-manylinux_2_39", "--only-binary", ":all:", "--upgrade",
         "--exclude-newer", week_ago],
        input="\n".join(WANTED), capture_output=True, text=True, check=True,
    ).stdout
    versions, needs, name = {}, {}, None
    for line in plan.splitlines():
        if m := re.match(r"([\w.-]+)==(\S+)", line):
            name = m[1]
            versions[name] = m[2]
            needs.setdefault(name, [])
        elif m := re.match(r"\s+#\s+(?:via\s+)?([\w.-]+)$", line):
            if m[1] not in ("via", "-"):
                needs.setdefault(m[1], []).append(name)
    packages = {}
    for name, version in sorted(versions.items()):
        with urllib.request.urlopen(f"https://pypi.org/pypi/{name}/{version}/json") as r:
            files = json.load(r)["urls"]
        hashes = sorted(f["digests"]["sha256"] for f in files if FITS.search(f["filename"]) and not f["yanked"])
        if not hashes:
            raise SystemExit(f"{name} {version} has no ready-built package for the Pi")
        packages[name] = {"version": version, "needs": sorted(needs[name]), "sha256": hashes}
    OUT.write_text(json.dumps(packages, indent=1) + "\n")
    print(f"{len(packages)} packages in {OUT}")


if __name__ == "__main__":
    main()
