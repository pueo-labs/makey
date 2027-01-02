#!/usr/bin/env python3
"""Regenerate crates/makey-core/data/parts.json.

Needs network access, and is only run by maintainers. The makey CLI never does
this. Geometry, holes, connectors and header nets come from the manufacturer's
EAGLE files. Names, prices and stock come from the manufacturer's product API.
CURATED holds what those files do not say; each value carries its basis.

Usage: python3 tools/catalog/build_catalog.py [--date YYYY-MM-DD]
"""
import argparse
import concurrent.futures
import datetime
import json
import pathlib
import re
import subprocess
import tempfile
import urllib.request

import import_eagle

OUT = pathlib.Path(__file__).resolve().parents[2] / "crates/makey-core/data/parts.json"

# mount: "lid" parts face the user, "base" parts sit on the floor.
# face: which PCB side faces the user ("bottom" = the side without the cable sockets).
# standoff_mm: gap between the lid's inner surface and the PCB on that side.
# max_ma: planning allowance for the power budget, deliberately high. Not a datasheet maximum.
CURATED = {
    "oled-1.3": dict(pid=938, repo="Adafruit-1.3inch-128x64-Mono-OLED-PCB", brd="Adafruit 1.3in 128x64 OLED STEMMA QT.brd",
        kind="display", does="1.3 inch 128x64 white OLED screen for text, numbers and simple graphics",
        mount="lid", face="bottom", standoff_mm=3.0, max_ma=60, i2c=["0x3D", "0x3C"], i2c_how="close the address jumper on the back of the board",
        opening="display", driver="ssd1306"),
    "oled-0.96": dict(pid=326, repo="Adafruit-128x64-Monochrome-OLED-PCB", brd="Adafruit 0.96in 128x64 OLED STEMMA QT.brd",
        kind="display", does="0.96 inch 128x64 white OLED screen for small readouts",
        mount="lid", face="bottom", standoff_mm=3.0, max_ma=60, i2c=["0x3D", "0x3C"], i2c_how="close the address jumper on the back of the board",
        opening="display", driver="ssd1306"),
    "knob": dict(pid=5880, repo="Adafruit-I2C-QT-Rotary-Encoder-PCB", brd="Adafruit I2C QT Rotary Encoder.brd",
        kind="input", does="Endless rotary knob with push button",
        mount="lid", face="bottom", standoff_mm=7.2, max_ma=40,
        i2c=["0x36", "0x37", "0x38", "0x39", "0x3A", "0x3B", "0x3C", "0x3D"], i2c_how="solder the A0/A1/A2 jumpers on the back (binary offset from 0x36)",
        opening={"shape": "round", "element": "SW1", "diameter_mm": 7.6}, driver="seesaw_encoder"),
    "light": dict(pid=4162, repo="Adafruit-VEML7700-PCB", brd="Adafruit VEML7700 STEMMA QT.brd",
        kind="sensor", does="Measures ambient light in lux",
        mount="lid", face="top", standoff_mm=3.6, max_ma=5, i2c=["0x10"],
        opening={"shape": "round", "value": "VEML7700", "diameter_mm": 8.0}, driver="veml7700"),
    "gesture": dict(pid=3595, repo="Adafruit-APDS9960-Breakout-PCB", brd="Adafruit APDS9960 Proximity Sensor.brd",
        kind="sensor", does="Detects hand proximity and swipes within about 10 to 20 cm, also colour and light",
        mount="lid", face="top", standoff_mm=3.6, max_ma=20, i2c=["0x39"],
        opening={"shape": "round", "value": "APDS-9960", "diameter_mm": 9.0}, driver="apds9960"),
    "distance": dict(pid=3967, repo="Adafruit-VL53L1X-PCB", brd="Adafruit VL53L1X.brd",
        kind="sensor", does="Laser distance from about 3 cm to 4 m",
        mount="lid", face="top", standoff_mm=3.6, max_ma=40, i2c=["0x29"],
        opening={"shape": "round", "value": "VL53L0X", "diameter_mm": 9.0}, driver="vl53l1x"),
    "uv": dict(pid=4831, repo="Adafruit-LTR390-PCB", brd="Adafruit_LTR390.brd",
        kind="sensor", does="Measures ultraviolet light",
        mount="lid", face="top", standoff_mm=3.6, max_ma=5, i2c=["0x53"],
        opening={"shape": "round", "value": "LTR390|LTR-390", "diameter_mm": 9.0}, driver="ltr390"),
    "climate": dict(pid=4885, repo="Adafruit-SHT40-PCB", brd="Adafruit SHT40.brd",
        kind="sensor", does="Temperature and humidity",
        mount="base", face="top", max_ma=5, i2c=["0x44"], vent=True, driver="sht4x"),
    "co2": dict(pid=5190, repo="Adafruit-SCD-4x-PCB", brd="Adafruit SCD-41.brd",
        kind="sensor", does="True CO2 in ppm, plus temperature and humidity",
        mount="base", face="top", max_ma=205, i2c=["0x62"], vent=True, tall_mm=8.0, driver="scd4x"),
    "clock": dict(pid=5188, repo="Adafruit-DS3231-Precision-RTC-Breakout-PCB", brd="Adafruit DS3231 STEMMA QT.brd",
        kind="time", does="Keeps accurate time without internet. Needs a CR1220 coin cell to survive power loss",
        mount="base", face="bottom", max_ma=5, i2c=["0x68"], driver="ds3231", also=["coin-cell"]),
    "motion": dict(pid=4438, repo="Adafruit-LSM6DSOX-PCB", brd="Adafruit_LSM6DSOX.brd",
        kind="sensor", does="Tilt, shake and rotation (accelerometer and gyroscope)",
        mount="base", face="top", max_ma=5, i2c=["0x6A", "0x6B"], i2c_how="close the address jumper on the back of the board", driver="lsm6dsox"),
    "tilt": dict(pid=2809, repo="Adafruit-LIS3DH-Breakout-PCB", brd="Adafruit LIS3DH.brd",
        kind="sensor", does="Tilt, tap and shake (accelerometer, low cost)",
        mount="base", face="top", max_ma=5, i2c=["0x18", "0x19"], i2c_how="connect the SDO pin to 3V", driver="lis3dh"),
    "haptic": dict(pid=2305, repo="Adafruit-DRV2605-PCB", brd="Adafruit DRV2605L STEMMA QT.brd",
        kind="output", does="Drives a small vibration motor with click and buzz effects. Motor sold separately",
        mount="base", face="top", max_ma=150, i2c=["0x5A"], driver="drv2605"),
    # Direct-wired parts: no board file, so no geometry is claimed beyond what is stated.
    "button": dict(pid=1505, kind="input", does="16 mm panel push button, press to act", wired=dict(signal="input_pullup", pins=["SIG", "GND"]),
        mount="panel", max_ma=1, opening={"shape": "round", "diameter_mm": 16.3}, driver="button",
        geometry_basis="16 mm panel hole from the product name; 20 mm behind-panel depth and 20 mm bezel are allowances to measure"),
    "leds": dict(pid=1426, kind="output", does="Addressable RGB LEDs on an 8-LED stick, chainable. Set count to the total number of LEDs", wired=dict(signal="neopixel", pins=["SIG", "5V", "GND"]),
        mount="external", max_ma_each=60, per_product=8, driver="neopixel"),
    "presence": dict(pid=189, kind="sensor", does="Detects people moving (PIR), several metres range", # Signal in the middle, as on the sensor: a plug put on backwards cannot put 5 V on its output.
        wired=dict(signal="input", pins=["GND", "SIG", "5V"]),
        mount="external", max_ma=5, driver="pir"),
    "buzzer": dict(pid=160, kind="output", does="Piezo buzzer for beeps and simple tunes", wired=dict(signal="pwm", pins=["SIG", "GND"]),
        mount="external", max_ma=5, driver="buzzer"),
}

BOARDS = {
    "feather-esp32-v2": dict(pid=5400, repo="Adafruit-ESP32-Feather-V2-PCB", brd="Adafruit ESP32 Feather V2.brd",
        pio_board="adafruit_feather_esp32_v2", qemu_machine="esp32", mcu="ESP32", variant="adafruit_feather_esp32_v2", psram=True, max_ma=130, wireless_ma=250,
        # ESP32: 34-39 are input only; 0, 2, 5, 12 and 15 are sampled at reset (ESP32 datasheet, strapping pins).
        input_only=[34, 35, 36, 37, 38, 39], strapping=[0, 2, 5, 12, 15], led_pins=[13], onboard_i2c={},
        net_gpio={"TX/IO8": 8, "RX/IO7": 7, "MISO": 21, "MOSI": 19, "SCK": 5, "A5_IO4": 4, "A4_I36": 36, "A3_I39": 39, "A2_I34": 34,
                  "A1_DAC1": 25, "A0_DAC2": 26, "I37": 37, "IO13_A12": 13, "IO12_A11": 12, "IO27_A10": 27, "IO33_A9": 33, "IO15_A8": 15,
                  "IO32_A7": 32, "IO14_A6": 14, "SCL": 20, "SDA": 22}),
    "feather-esp32-s3": dict(pid=5323, repo="Adafruit-Feather-ESP32-S3-PCB", brd="Adafruit ESP32-S3 8MB No PSRAM.brd",
        pio_board="adafruit_feather_esp32s3_nopsram", qemu_machine="esp32s3", mcu="ESP32-S3", variant="adafruit_feather_esp32s3_nopsram", psram=False, max_ma=130, wireless_ma=250,
        # ESP32-S3: 0, 3, 45 and 46 are sampled at reset (ESP32-S3 datasheet, strapping pins).
        input_only=[], strapping=[0, 3, 45, 46], led_pins=[13], onboard_i2c={"0x36": "MAX17048 battery monitor", "0x0B": "LC709203F battery monitor (older boards)"},
        net_gpio={"TX": 39, "RX": 38, "MISO": 37, "MOSI": 35, "SCK": 36, "A5": 8, "A4": 14, "A3": 15, "A2": 16, "A1": 17, "A0": 18,
                  "D13": 13, "D12": 12, "D11": 11, "D10": 10, "D9": 9, "D6": 6, "D5": 5, "SCL": 4, "SDA": 3}),
}
# Names in arduino-esp32's pins_arduino.h that must agree with net_gpio.
VARIANT_CHECK = {
    "feather-esp32-v2": {"TX": "TX/IO8", "RX": "RX/IO7", "MISO": "MISO", "MOSI": "MOSI", "SCK": "SCK", "A0": "A0_DAC2", "A1": "A1_DAC1", "A2": "A2_I34",
                         "A3": "A3_I39", "A4": "A4_I36", "A5": "A5_IO4", "SCL": "SCL", "SDA": "SDA", "A12": "IO13_A12", "A11": "IO12_A11",
                         "A10": "IO27_A10", "A9": "IO33_A9", "A8": "IO15_A8", "A7": "IO32_A7", "A6": "IO14_A6"},
    "feather-esp32-s3": {k: k for k in ("TX", "RX", "MISO", "MOSI", "SCK", "A0", "A1", "A2", "A3", "A4", "A5", "SCL", "SDA")}
                        | {"A14": "D13", "A13": "D12", "A12": "D11", "A11": "D10", "A10": "D9", "A9": "D6", "A8": "D5"},
}
# Seeed has no product API and no board files in a form this script reads. The
# outline and pin rows come from KiCad's footprint for the XIAO ESP32C3, which
# has the same body; pins from arduino-esp32's variants/XIAO_ESP32C6.
def xiao_c6(date):
    nets = [("D0", 0), ("D1", 1), ("D2", 2), ("D3", 21), ("SDA", 22), ("SCL", 23), ("TX", 16),
            ("RX", 17), ("SCK", 19), ("MISO", 20), ("MOSI", 18), ("3V3", None), ("GND", None), ("VBUS", None)]
    role = {"3V3": "3V3", "GND": "GND", "VBUS": "5V"}
    # Footprint x across, y down, USB up. Turned so USB faces left, as here.
    pins = [{"header": "JP1" if i < 7 else "JP3", "pin": i + 1 if i < 7 else i - 6,
             "at": [round((2.54 * i if i < 7 else 2.54 * (13 - i)) + 2.88, 3), 1.28 if i < 7 else 16.52],
             "net": net, "role": role.get(net, "GPIO"), "gpio": gpio} for i, (net, gpio) in enumerate(nets)]
    return {"id": "xiao-esp32c6", "kind": "board", "does": "",
            "product": {"maker": "Seeed Studio", "pid": 113991254, "name": "Seeed Studio XIAO ESP32C6, 3 pack",
                        "url": "https://www.seeedstudio.com/XIAO-Series-and-accessories.html", "price_usd": 13.04, "in_stock": None, "checked": "2027-01-01"},
            "per_product": 3, "max_ma": 130, "power_basis": "planning allowance, not a datasheet maximum", "wireless_ma": 250,
            "size_mm": [21.0, 17.8], "holes": [], "qt": [],
            "tall": [{"name": "USB Type C", "side": "top", "box": [-1.2, 4.9, 6.2, 12.9], "tall_mm": 3.4},
                     {"name": "radio module", "side": "top", "box": [6.5, 2.4, 20.8, 15.4], "tall_mm": 3.0}],
            "geometry_basis": "outline and pin rows from the KiCad footprint; board thickness and component heights are allowances to measure",
            "source": {"repo": "https://gitlab.com/kicad/libraries/kicad-footprints", "commit": "KiCad 10.0 release",
                       "file": "RF_Module.pretty/MCU_Seeed_ESP32C3.kicad_mod", "sha256": "a17c15ffc2ba7187439c4190c6ea6144182f9cc076d7213410e1a231528d9a6c"},
            "pins": pins, "usb": {"at": [0.0, 8.9], "box": [-1.2, 4.9, 6.2, 12.9], "side": "left"},
            "pio_board": "seeed_xiao_esp32c6", "qemu_machine": "esp32c6", "emulator": "qemu-esp-riscv", "mcu": "ESP32-C6",
            # ESP32-C6: 4, 5, 8, 9 and 15 are sampled at reset (datasheet, strapping pins).
            "input_only": [], "strapping": [4, 5, 8, 9, 15], "led_pins": [15], "onboard_i2c": {}, "psram": False}


# Raspberry Pi: outline, holes, header and ports from the official mechanical
# drawings (datasheets.raspberrypi.com). Every model shares one 40-pin header.
PI_HEADER = ["3V3", "5V", "SDA:2", "5V", "SCL:3", "GND", "GPIO4:4", "TX:14", "GND", "RX:15", "GPIO17:17", "GPIO18:18",
             "GPIO27:27", "GND", "GPIO22:22", "GPIO23:23", "3V3", "GPIO24:24", "MOSI:10", "GND", "MISO:9", "GPIO25:25",
             "SCK:11", "CE0:8", "GND", "CE1:7", "ID_SD:0", "ID_SC:1", "GPIO5:5", "GND", "GPIO6:6", "GPIO12:12", "GPIO13:13",
             "GND", "GPIO19:19", "GPIO16:16", "GPIO26:26", "GPIO20:20", "GND", "GPIO21:21"]


def raspberry_pi(key, pid, date, size, hole_y, ports, tall, **more):
    pins = []
    for i, spec in enumerate(PI_HEADER):
        net, _, gpio = spec.partition(":")
        role = net if net in ("3V3", "5V", "GND") else "ID" if net.startswith("ID_") else "GPIO"
        # Pin 1 is the lower left one; odd pins are the lower row.
        at = [round(8.37 + 2.54 * (i // 2), 3), round(hole_y + (1.27 if i % 2 else -1.27), 3)]
        pins.append({"header": "P1", "pin": i + 1, "at": at, "net": net, "role": role, "gpio": int(gpio) if gpio else None})
    rows = (hole_y - 2.6, hole_y + 2.6)
    return {"id": key, "kind": "board", "does": "", "family": "pi", "product": product(pid, date), "mcu": "Raspberry Pi",
            "size_mm": size, "holes": [[x, y, 2.7] for x in (3.5, 61.5) for y in (3.5, hole_y)], "pins": pins,
            # Parts join at header pins 1, 3, 5 and 6 through a cable with four loose sockets.
            "qt": [{"at": [10.9, hole_y], "side": "top"}],
            "tall": [{"name": "header", "side": "top", "box": [7.1, rows[0], 57.9, rows[1]], "tall_mm": 8.5}] + tall,
            "ports": [dict(zip(("name", "side", "at", "up", "cut"), p)) for p in ports],
            "power_basis": "planning allowance, not a datasheet maximum", "strapping": [0, 1], "input_only": [], "led_pins": [], "onboard_i2c": {},
            "geometry_basis": "outline, holes, header and port centres from the official drawing; component heights and openings are allowances to measure", **more}


def raspberry_pis(date):
    box = lambda name, x0, y0, x1, y1, h, side="top": {"name": name, "side": side, "box": [x0, y0, x1, y1], "tall_mm": h}
    return [
        raspberry_pi("pi-5", 6007, date, [85.0, 56.0], 52.5,
            [("USB-C power", "bottom", 11.2, 1.6, [13.4, 7.6]), ("HDMI", "bottom", 32.5, 1.7, [27.5, 8.0]),
             ("network", "right", 10.2, 6.8, [17.0, 15.0]), ("USB", "right", 38.05, 8.1, [35.5, 18.0]),
             ("power button", "left", 18.4, 1.5, [6.0, 5.0])],
            [box("USB-C", 6.7, -1.0, 15.7, 6.3, 3.4), box("HDMI 0", 22.5, -1.5, 29.1, 7.0, 3.6), box("HDMI 1", 35.9, -1.5, 42.5, 7.0, 3.6),
             box("network", 66.7, 2.2, 88.0, 18.2, 13.6), box("USB A", 70.9, 22.1, 88.0, 36.1, 16.2), box("USB B", 70.9, 40.0, 88.0, 54.0, 16.2),
             box("cooler and chips", 7.0, 8.0, 65.0, 48.5, 14.5), box("SD card", -2.6, 22.0, 15.0, 34.0, 1.8, "bottom")],
            max_ma=2400, supply_ma=5000, rail_ma=500, hat_gap_mm=16.0, also=["cooler"]),
        raspberry_pi("pi-zero-2w", 6008, date, [65.0, 30.0], 26.5,
            [("mini HDMI", "bottom", 12.4, 1.7, [14.6, 9.0]), ("USB and power", "bottom", 47.7, 1.4, [24.6, 9.0])],
            [box("mini HDMI", 6.8, -0.8, 18.0, 6.9, 3.4), box("USB", 37.6, -1.2, 45.2, 5.0, 2.8), box("USB power", 50.2, -1.2, 57.8, 5.0, 2.8),
             box("SD card", -2.6, 11.0, 13.0, 23.0, 1.6), box("chips", 14.0, 6.9, 50.5, 22.0, 1.8)],
            max_ma=700, supply_ma=2000, rail_ma=500, hat_gap_mm=11.0),
    ]


EXTRAS = {"cable-50": 4399, "cable-100": 4210, "cable-200": 4401, "coin-cell": 380, "cable-pi": 4397, "header-11": 2222, "header-16": 1979,
          "standoff-11": 2336, "standoff-16": 2337, "cooler": 5815}


def get(url):
    req = urllib.request.Request(url, headers={"User-Agent": "parts-catalog-builder"})
    with urllib.request.urlopen(req, timeout=30) as r:
        return r.read()


def gh(path, *extra):
    return subprocess.run(["gh", "api", path, *extra], check=True, capture_output=True).stdout


def product(pid, date):
    d = json.loads(get(f"https://www.adafruit.com/api/product/{pid}"))
    stock = str(d["product_stock"])
    units = int(stock) if re.fullmatch(r"-?\d+", stock) else None
    return {"maker": "Adafruit", "pid": pid, "name": d["product_name"], "url": f"https://www.adafruit.com/product/{pid}",
            "price_usd": float(d["product_price"]), "in_stock": stock == "in stock" or bool(units and units > 0), "checked": date}


def geometry(spec, tmp):
    repo = f"repos/adafruit/{spec['repo']}"
    commit = json.loads(gh(f"{repo}/commits?per_page=1"))[0]["sha"]
    tree = json.loads(gh(f"{repo}/git/trees/{commit}?recursive=1"))["tree"]
    blob = next(t["sha"] for t in tree if t["path"] == spec["brd"])
    path = pathlib.Path(tmp) / f"{blob}.brd"
    path.write_bytes(gh(f"{repo}/git/blobs/{blob}", "-H", "Accept: application/vnd.github.raw"))
    b = import_eagle.parse(path)
    b["source"] = {"repo": f"https://github.com/adafruit/{spec['repo']}", "commit": commit, "file": spec["brd"], "sha256": b.pop("sha256")}
    b["path"] = path
    return b


def display_window(b):
    """Visible area: the layer 51 rectangle inside the display's package."""
    import xml.etree.ElementTree as ET
    c = next(c for c in b["components"] if "UG-2864" in c["pkg"])
    xs, ys = [], []
    for p in ET.parse(b["path"]).getroot().iter("package"):
        if p.get("name") == c["pkg"]:
            for w in p.findall("wire"):
                if w.get("layer") == "51" and w.get("y1") != "-7.5":
                    xs += [float(w.get("x1")), float(w.get("x2"))]
                    ys += [float(w.get("y1")), float(w.get("y2"))]
    sx = -1 if c["bottom"] else 1
    x = sorted((c["at"][0] + sx * min(xs), c["at"][0] + sx * max(xs)))
    return {"shape": "rect", "min": [round(x[0], 3), round(c["at"][1] + min(ys), 3)], "max": [round(x[1], 3), round(c["at"][1] + max(ys), 3)]}


def connector_side(at, size):
    w, h = size
    return min((at[0], "left"), (w - at[0], "right"), (at[1], "bottom"), (h - at[1], "top"))[1]


def entry(pid_key, spec, tmp, date):
    e = {"id": pid_key, "kind": spec.get("kind", "board"), "does": spec.get("does", ""), "product": product(spec["pid"], date),
         "max_ma": spec.get("max_ma", 0), "power_basis": "planning allowance, not a datasheet maximum"}
    for k in ("mount", "face", "standoff_mm", "i2c", "i2c_how", "vent", "wired", "driver", "max_ma_each", "per_product", "also", "geometry_basis"):
        if k in spec:
            e[k] = spec[k]
    opening = spec.get("opening")
    if "repo" in spec:
        b = geometry(spec, tmp)
        plated = [(*p["xy"], p["drill"]) for p in b["pads"] if "MOUNTINGHOLE" in p["pkg"]]
        e["size_mm"] = list(b["size_mm"])
        e["holes"] = [list(h) for h in sorted(set(plated + [h for h in b["holes"] if 2.0 <= h[2] <= 3.2]))]
        qt = [c for c in b["components"] if "JST_SH4" in c["pkg"]]
        assert qt, f"{pid_key}: no STEMMA QT connector in {spec['brd']}"
        e["qt"] = [{"at": list(c["at"]), "side": connector_side(c["at"], b["size_mm"])} for c in qt]
        boxes = []
        for c in b["components"]:
            if not c["bbox"]:
                continue
            tall = None
            if "JST_SH4" in c["pkg"]:
                tall = 3.0
            elif "JSTPH" in c["pkg"]:
                tall = 8.0
            elif "USB_C" in c["pkg"]:
                tall = 3.4
            elif "UG-2864" in c["pkg"]:
                tall = 2.6
            elif c["pkg"] == "PEC11+SWITCH":
                tall = 7.0
            elif re.search(r"CR1220", c["pkg"] + c["value"]):
                tall = 5.5
            elif "SCD4" in (c["pkg"] + c["value"]).upper():
                tall = spec.get("tall_mm", 8.0)
            if tall:
                for box in c["strips"] or [c["bbox"]]:
                    boxes.append({"name": c["value"] or c["name"], "side": "bottom" if c["bottom"] else "top",
                                  "box": [round(v, 3) for v in box], "tall_mm": tall})
        e["tall"] = boxes
        e["height_basis"] = "component heights are allowances; footprints are from the board file"
        e["source"] = b["source"]
        if opening == "display":
            e["opening"] = display_window(b)
        elif opening:
            want = opening
            c = next(c for c in b["components"] if c["name"] == want.get("element") or ("value" in want and re.fullmatch(want["value"], c["value"]))
                     or ("value" in want and re.search(want["value"], c["pkg"])))
            e["opening"] = {"shape": "round", "at": list(c["at"]), "diameter_mm": want["diameter_mm"]}
        if pid_key in BOARDS:
            hdr = [p for p in b["pads"] if re.fullmatch(r"1X1[26]_ROUND", p["pkg"])]
            pins = []
            for p in hdr:
                net = (p["net"] or "").lstrip("!")
                gpio = spec["net_gpio"].get(net)
                role = {"3.3V": "3V3", "GND": "GND", "VBUS": "5V", "VBAT": "BAT", "EN": "EN", "RESET": "RST"}.get(net, "GPIO" if gpio is not None else "NC")
                pins.append({"header": p["el"], "pin": int(p["pad"]), "at": list(p["xy"]), "net": net, "role": role, "gpio": gpio})
            e["pins"] = pins
            usb = next(c for c in b["components"] if "USB_C" in c["pkg"])
            e["usb"] = {"at": list(usb["at"]), "box": usb["bbox"], "side": "left"}
            unmapped = [p["net"] for p in pins if p["role"] == "NC" and p["net"] not in ("", "TXD0")]
            assert not unmapped, unmapped
    elif opening:
        e["opening"] = opening
    return e


def check_variant(key, spec):
    src = get(f"https://raw.githubusercontent.com/espressif/arduino-esp32/master/variants/{spec['variant']}/pins_arduino.h").decode()
    for name, net in VARIANT_CHECK[key].items():
        m = re.search(rf"static const uint8_t {name} = (\d+);", src)
        assert m and int(m[1]) == spec["net_gpio"][net], f"{key}: {name} -> {net} disagrees with arduino-esp32"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--date", default=datetime.date.today().isoformat())
    a = ap.parse_args()
    with tempfile.TemporaryDirectory() as tmp, concurrent.futures.ThreadPoolExecutor(8) as pool:
        jobs = {k: pool.submit(entry, k, s, tmp, a.date) for k, s in (BOARDS | CURATED).items()}
        boards = []
        for k, s in BOARDS.items():
            check_variant(k, s)
            e = jobs[k].result()
            e |= {x: s[x] for x in ("pio_board", "qemu_machine", "mcu", "input_only", "strapping", "led_pins", "onboard_i2c", "wireless_ma", "psram")} | {"emulator": "qemu-esp"}
            boards.append(e)
        boards += [xiao_c6(a.date), *raspberry_pis(a.date)]
        parts = [jobs[k].result() for k in CURATED]
        extras = {k: product(v, a.date) for k, v in EXTRAS.items()}
    OUT.write_text(json.dumps({"catalog_date": a.date, "attribution": "Dimensions and nets extracted from Adafruit open hardware board files (CC BY-SA); names, prices and stock from adafruit.com.",
                               "boards": boards, "parts": parts, "extras": extras}, indent=1) + "\n")
    print(f"wrote {OUT} boards={len(boards)} parts={len(parts)}")


if __name__ == "__main__":
    main()
