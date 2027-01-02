#!/usr/bin/env python3
"""Runs every real Raspberry Pi driver, with the real libraries, against the fake
chips in pi_fakes.py. Started by check-pi-drivers.sh. Proves nothing about wiring.

  pi_driver_check.py drivers               each driver by itself
  pi_driver_check.py program DIR present   a generated program with every chip there
  pi_driver_check.py program DIR absent    the same with nothing connected
  pi_driver_check.py packages              packages.json against what is installed
"""
import contextlib
import io
import json
import math
import os
import pathlib
import runpy
import sys
import threading
import time
from datetime import datetime, timedelta, timezone

HERE = pathlib.Path(__file__).resolve().parent
TEMPLATES = HERE.parent / "crates/makey-core/templates/pi"
sys.path.insert(0, str(HERE))

import pi_fakes as fakes  # noqa: E402

failed = 0


def check(what, good, seen=""):
    global failed
    failed += not good
    if not good:
        print(f"FAIL {what}: {seen}")


def near(a, b, part=0.005):
    return abs(a - b) <= abs(b) * part + 0.005


def until(part, done, seconds=8):
    """Ticks like the program does, until `done` or out of time."""
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        part.tick()
        if done():
            return True
        time.sleep(0.005)
    return False


def quietly(action, *args):
    with contextlib.redirect_stdout(io.StringIO()) as out:
        result = action(*args)
    return result, out.getvalue()


def i2c_cases():
    """driver, class, address, a new chip, is its reading right, is it unknown again."""
    from makey_parts import apds9960, drv2605, ds3231, lis3dh, lsm6dsox, ltr390
    from makey_parts import scd4x, seesaw_encoder, sht4x, ssd1306, veml7700, vl53l1x

    g = 9.80665
    kept = datetime(2030, 1, 2, 3, 4, 5)  # the chip keeps UTC
    local = kept.replace(tzinfo=timezone.utc).astimezone().replace(tzinfo=None)
    return [
        ("scd4x", scd4x.Co2Part, 0x62, lambda: fakes.SCD4x(812, 22.5, 45),
         lambda p: p.co2_ppm == 812 and near(p.temperature_c, 22.5) and near(p.humidity_pct, 45),
         lambda p: p.co2_ppm == 0 and math.isnan(p.temperature_c)),
        ("sht4x", sht4x.ClimatePart, 0x44, lambda: fakes.SHT4x(21.5, 48),
         lambda p: near(p.temperature_c, 21.5) and near(p.humidity_pct, 48),
         lambda p: math.isnan(p.temperature_c) and math.isnan(p.humidity_pct)),
        ("veml7700", veml7700.LightPart, 0x10, lambda: fakes.VEML7700(537.6),
         lambda p: near(p.lux, 537.6), lambda p: math.isnan(p.lux)),
        ("ltr390", ltr390.UvPart, 0x53, lambda: fakes.LTR390(1234),
         lambda p: p.raw == 1234, lambda p: p.raw == 0),
        ("vl53l1x", vl53l1x.DistancePart, 0x29, lambda: fakes.VL53L1X(742),
         lambda p: p.mm == 742, lambda p: p.mm == -1),
        ("lsm6dsox", lsm6dsox.MotionPart, 0x6B, lambda: fakes.LSM6DSOX((0.5, 0, 1), (90, 0, -45)),
         lambda p: near(p.ax, g / 2) and near(p.ay, 0) and near(p.az, g)
         and near(p.gx, math.pi / 2) and near(p.gz, -math.pi / 4),
         lambda p: p.az == 0 and p.gx == 0),
        # Adafruit's driver reads 2.3% low against the datasheet's scale.
        ("lis3dh", lis3dh.TiltPart, 0x19, lambda: fakes.LIS3DH((0, 0.5, 1)),
         lambda p: near(p.ay, g / 2, 0.03) and near(p.az, g, 0.03), lambda p: p.az == 0),
        ("ds3231", ds3231.ClockPart, 0x68, lambda: fakes.DS3231(kept),
         lambda p: p.now == local, lambda p: abs(p.now - datetime.now()) < timedelta(seconds=5)),
        ("drv2605", drv2605.HapticPart, 0x5A, fakes.DRV2605, lambda p: True, lambda p: True),
        ("seesaw_encoder", seesaw_encoder.KnobPart, 0x37, fakes.Seesaw,
         lambda p: p.turned == 0 and not p.pressed, lambda p: not p.pressed),
        ("apds9960", apds9960.GesturePart, 0x39, fakes.APDS9960,
         lambda p: p.swipe == "", lambda p: p.swipe == ""),
        ("ssd1306", lambda a: ssd1306.ScreenPart("screen", a), 0x3C, fakes.SSD1306,
         lambda p: True, lambda p: True),
    ]


def use(part):
    """Calls what app.py would call, whether or not the part is there."""
    if hasattr(part, "play"):
        part.play(1)
    if hasattr(part, "show"):
        part.clear()
        part.centered(str(time.monotonic()), 20, 1)
        part.show()


def check_i2c(can_ask):
    from makey_parts import common

    bus, pi = fakes.FakeSMBus, "Pi Zero 2 W bus" if can_ask else "Pi 5 bus"
    fakes.install(can_ask=can_ask)
    common._bus = None
    common.RETRY_MS = 50
    for name, make, address, chip, right, unknown in i2c_cases():
        say = f"{name} on a {pi}"
        bus.chips = {address: chip()}
        part = make(address)
        check(f"{say} starts", quietly(part.start, name)[0], part._reason)
        check(f"{say} reads the right value", until(part, lambda: right(part)), vars(part))
        check(f"{say} reports JSON", json.loads(json.dumps(part.report(), allow_nan=False)) is not None)

        # Nothing about the driver is changed from here on, its pace included.
        bus.glitches = 1
        (used_up, out) = quietly(until, part, lambda: bus.glitches == 0)
        check(f"{say} forgives one lost message", used_up and part.ok and not out, out)

        bus.chips = {}
        (_, out) = quietly(until, part, lambda: not part.ok)
        check(f"{say} notices it was unplugged", not part.ok and "MAKEY LOST" in out, out)
        check(f"{say} forgets old readings", unknown(part), vars(part))
        (_, out) = quietly(until, part, lambda: use(part), 0.3)
        check(f"{say} stays quiet while it is away", "MAKEY BACK" not in out and out.count("\n") <= 1, out)

        bus.chips = {address: chip()}
        (back, out) = quietly(until, part, lambda: part.ok and right(part))
        check(f"{say} comes back", back and "MAKEY BACK" in out, (out, vars(part)))
        quietly(part.stop)

        bus.chips = {}
        part = make(address)
        (ok, out) = quietly(part.start, name)
        check(f"{say} is missing when absent", not ok and "MAKEY NOTE" in out, out)
        use(part)
        print(f"ok   {say}" if not failed else f"     {say} done")


def check_behaviour():
    """What needs more than one reading."""
    from makey_parts import apds9960, ds3231, ltr390, scd4x, seesaw_encoder, ssd1306, vl53l1x

    bus = fakes.FakeSMBus
    fakes.install()

    def put(address, chip, part):
        bus.chips[address] = chip
        check(f"{part} starts", quietly(part.start, type(part).__name__)[0], part._reason)
        return chip, part

    chip, far = put(0x29, fakes.VL53L1X(742), vl53l1x.DistancePart(0x29))
    until(far, lambda: far.mm == 742)
    chip.mm = None
    check("nothing in range is -1", until(far, lambda: far.mm == -1), far.mm)

    # A power dip: the chip answers again, but has forgotten to measure.
    chip.next = None
    (_, out) = quietly(until, far, lambda: not far.ok)
    check("a distance sensor that stopped measuring is noticed", not far.ok, out)
    chip.mm = 300
    check("and started again", quietly(until, far, lambda: far.mm == 300)[0], far.mm)

    chip, knob = put(0x36, fakes.Seesaw(), seesaw_encoder.KnobPart(0x36))
    chip.count = -3  # three clicks clockwise
    knob.tick()
    check("clockwise counts up", (knob.position, knob.turned) == (3, 3), vars(knob))
    knob.tick()
    check("turned is true once", (knob.position, knob.turned) == (3, 0), vars(knob))
    chip.down = True
    seen = []
    for _ in range(3):
        knob.tick()
        seen.append((knob.clicked, knob.pressed))
    check("a press clicks once", seen == [(True, True), (False, True), (False, True)], seen)
    bus.chips.pop(0x36)
    quietly(until, knob, lambda: not knob.ok)
    chip = bus.chips[0x36] = fakes.Seesaw()
    quietly(until, knob, lambda: knob.ok)
    chip.count = 1
    knob.tick()
    check("position survives a loose cable", (knob.position, knob.turned) == (2, -1), vars(knob))

    chip, hand = put(0x39, fakes.APDS9960(), apds9960.GesturePart(0x39))
    from adafruit_apds9960.apds9960 import APDS9960 as Library

    near_side, far_side = 200, 60
    for letter, code, first in (("U", 1, (1, 0, 0, 0)), ("D", 2, (0, 1, 0, 0)), ("L", 3, (0, 0, 1, 0)), ("R", 4, (0, 0, 0, 1))):
        side = first.index(1)
        start = [120] * 4
        start[side], start[side ^ 1] = near_side, far_side
        stop = [120] * 4
        stop[side], stop[side ^ 1] = far_side, near_side
        path = [start, [120] * 4, stop]
        chip.wave([255] * 4, *path, [3, 2, 1, 0])
        seen = []
        until(hand, lambda: seen.append(hand.swipe) or hand.swipe, 2)
        hand.tick()
        check(f"a swipe {letter} is seen once", seen[-1] == letter and hand.swipe == "", seen)
        chip.wave(*path)
        check(f"Adafruit's own code agrees on {letter}", hand._chip.gesture() == code)
    chip.endless = [120] * 4
    most = 0
    for _ in range(20):
        before = bus.messages
        hand.tick()
        most = max(most, bus.messages - before)
        time.sleep(0.02)
    check("a resting hand does not hold up the program", most <= 4, most)

    bus.chips[0x68] = fakes.DS3231(None)
    clock = ds3231.ClockPart(0x68)
    clock.start("clock")
    clock.tick()
    check("a clock that lost its time is set from the Pi", abs(clock.now - datetime.now()) < timedelta(seconds=3), clock.now)
    check("and remembers that it is right", not bus.chips[0x68].r[0x0F] & 0x80)
    synced = pathlib.Path(os.environ["XDG_STATE_HOME"]) / "synchronized"
    synced.write_text("")
    ds3231.SYNCED = str(synced)
    bus.chips[0x68] = fakes.DS3231(datetime(2030, 1, 2, 3, 4, 5))
    clock = ds3231.ClockPart(0x68)
    clock.start("clock")
    clock.tick()
    clock.read()
    check("internet time corrects a wrong clock", abs(clock.now - datetime.now()) < timedelta(seconds=3), clock.now)
    bus.chips[0x68] = fakes.DS3231(datetime(2030, 1, 2, 3, 4, 5))
    clock._check.last = None
    clock.read()
    clock.read()
    check("and does so again later", abs(clock.now - datetime.now()) < timedelta(seconds=3), clock.now)
    zone = os.environ.get("TZ")
    shown = []
    for name in ("UTC0", "XYZ-2"):
        os.environ["TZ"] = name
        time.tzset()
        clock._read_time()
        shown.append(clock.now)
    check("summer time moves the clock at once", timedelta(hours=1.9) < shown[1] - shown[0] < timedelta(hours=2.1), shown)
    os.environ.pop("TZ") if zone is None else os.environ.update(TZ=zone)
    time.tzset()

    for name, part, seconds in (("co2", scd4x.Co2Part(0x62), 30), ("uv", ltr390.UvPart(0x53), 5)):
        bus.chips[0x62], bus.chips[0x53] = fakes.SCD4x(700, 20, 40), fakes.LTR390(5)
        part.start(name)
        until(part, lambda: part.report().get("co2_ppm") or part.report().get("uv_raw"))
        bus.chips[0x62].measuring = False
        bus.chips[0x53].r[0] = 0
        part._fresh -= seconds * 1000
        quietly(until, part, lambda: not part.ok)
        check(f"{name} that stopped measuring is noticed", not part.ok)

    chip, screen = put(0x3D, fakes.SSD1306(), ssd1306.ScreenPart("screen", 0x3D))

    def same():
        wrong = [(x, y) for x in range(128) for y in range(64) if chip.lit(x, y) != bool(screen.image.getpixel((x, y)))]
        return not wrong, wrong[:5]

    check("the screen starts blank", *same())
    screen.centered("21.5 \u00b0C", 4, 2)
    screen.canvas.line((0, 63, 127, 20), fill=1)
    screen.canvas.point((127, 0), fill=1)
    screen.show()
    check("the screen shows the canvas", *same())
    chip.bytes_in = 0
    screen.show()
    check("an unchanged picture sends nothing", chip.bytes_in == 0, chip.bytes_in)
    screen.canvas.rectangle((0, 24, 127, 31), fill=1)
    screen.show()
    check("a changed row sends only that row", *same())
    check("and is small", chip.bytes_in < 160, chip.bytes_in)
    bus.chips.pop(0x3D)
    quietly(until, screen, lambda: not screen.ok)
    screen.text("back", 3, 40)
    screen.show()
    chip = bus.chips[0x3D] = fakes.SSD1306()
    quietly(until, screen, lambda: screen.ok)
    check("a screen that returns shows the latest picture", *same())
    screen.stop()
    check("the screen goes dark at the end", not chip.on)
    print("ok   behaviour over time" if not failed else "     behaviour done")


def check_restarts():
    """A power dip too short to notice: the chip answers, but forgot its setup."""
    bus = fakes.FakeSMBus
    fakes.install()
    for name, make, address, chip, right, _ in i2c_cases():
        if name == "ds3231":
            continue  # its battery keeps it going
        bus.chips = {address: chip()}
        part = make(address)
        quietly(part.start, name)
        quietly(until, part, lambda: right(part))
        if name == "seesaw_encoder":
            bus.chips[address].count -= 3
            until(part, lambda: part.position == 3, 1)
        if name == "ssd1306":
            use(part)
        new = bus.chips[address] = chip()
        quietly(until, part, lambda: False, 0.1)

        def well():
            if name == "ssd1306":
                if not new.on or new.flipped != {0xA1, 0xC8} or new.set.get(0x8D) != [0x14]:
                    return False
                return all(new.lit(x, y) == bool(part.image.getpixel((x, y))) for x in range(0, 128, 3) for y in range(64))
            if name == "drv2605":
                return new.r[1] == 0 and new.r[3] == 1
            if name == "apds9960":
                return new.r[0x80] & 0x45 == 0x45
            if name == "seesaw_encoder":
                return new.pulled_up and part.position == 3 and not part.pressed
            return right(part)

        quietly(until, part, lambda: part.ok and well(), 9)
        check(f"{name} works again after it restarted", part.ok and well(), vars(part))
    print("ok   restarted chips" if not failed else "     restarts done")


def check_spi():
    from makey_parts.neopixel import LedsPart

    fakes.install()
    sent = fakes.FakeSpi.sent
    sent.clear()
    strip = LedsPart(count=3, cap=100)
    check("leds start", strip.start("leds"))
    check("leds start dark", fakes.see_leds(*sent[-1]) == [], sent[-1]) if not any(sent[-1][1]) else check(
        "leds start dark", fakes.see_leds(*sent[-1]) == [(0, 0, 0)] * 3
    )
    strip.fill(255, 255, 255)
    strip.show()
    check("full white stays at the cap", fakes.see_leds(*sent[-1]) == [(100, 100, 100)] * 3, fakes.see_leds(*sent[-1]))
    strip.brightness(7)  # out of range on purpose
    strip.set(0, 255, 0, 0)
    strip.set(1, 0, 255, 0)
    strip.set(2, 0, 51, 999)
    strip.set(3, 1, 1, 1)
    strip.show()
    check("colours and order", fakes.see_leds(*sent[-1]) == [(100, 0, 0), (0, 100, 0), (0, 20, 100)], fakes.see_leds(*sent[-1]))
    strip.brightness(0.5)
    strip.show()
    check("half brightness", fakes.see_leds(*sent[-1])[0] == (50, 0, 0), fakes.see_leds(*sent[-1]))
    strip.stop()
    check("leds go dark at the end", set(fakes.see_leds(*sent[-1])) == {(0, 0, 0)})
    long = LedsPart(count=300, cap=255)
    long.start("leds")
    long.fill(1, 2, 3)
    long.show()
    check("300 leds fit in one message", fakes.see_leds(*sent[-1]) == [(1, 2, 3)] * 300)
    fakes.FakeSpi.missing = True
    (ok, out) = quietly(LedsPart(3, 9).start, "leds")
    check("leds are missing while SPI is off", not ok and "SPI is turned off" in out, out)
    print("ok   neopixel" if not failed else "     neopixel done")


def check_gpio():
    from gpiozero import Device

    from makey_parts.button import ButtonPart
    from makey_parts.buzzer import BuzzerPart
    from makey_parts.pir import PresencePart

    fakes.install()
    button, someone, buzzer = ButtonPart(17), PresencePart(27), BuzzerPart(22)
    for p in (button, someone, buzzer):
        check(f"{type(p).__name__} starts", p.start("x"), p._reason)
    pin = Device.pin_factory.pin(17)
    check("the button uses the pull-up", pin.pull == "up")
    button.tick()
    check("not pressed", not button.pressed and not button.clicked)
    time.sleep(0.03)
    pin.drive_low()
    seen = []
    for _ in range(3):
        button.tick()
        seen.append((button.clicked, button.pressed))
        time.sleep(0.01)
    check("a press clicks once", seen == [(True, True), (False, True), (False, True)], seen)
    time.sleep(0.03)
    pin.drive_high()
    button.tick()
    check("let go", not button.pressed and not button.clicked)
    time.sleep(0.03)
    pin.drive_low()
    pin.drive_high()
    button.tick()
    first = (button.clicked, button.pressed)
    time.sleep(0.03)
    button.tick()
    check("a quick tap between two loops counts", first == (True, True) and not button.pressed, first)

    pin = Device.pin_factory.pin(27)
    check("the presence sensor is pulled down", pin.pull == "down")
    someone.tick()
    check("nobody", not someone.present)
    pin.drive_high()
    someone.tick()
    check("someone", someone.present)

    pin = Device.pin_factory.pin(22)
    buzzer.beep(1200, 120)
    check("the buzzer sounds", (pin.frequency, pin.state) == (1200, 0.5), (pin.frequency, pin.state))
    buzzer.beep(440, 150)
    time.sleep(0.13)
    check("a new beep replaces the old one", (pin.frequency, pin.state) == (440, 0.5), (pin.frequency, pin.state))
    time.sleep(0.4)
    check("and stops by itself", pin.state == 0, pin.state)
    for p in (button, someone, buzzer):
        p.stop()
    print("ok   button, pir, buzzer" if not failed else "     gpio done")


def check_program(folder, present, can_ask, seconds=14):
    """main.py as it runs on a Pi, for a while, then stopped like systemd does."""
    import signal

    fakes.install(present, can_ask)
    if not present:
        os.environ["GPIOZERO_PIN_FACTORY"] = "lgpio"  # not installed here, so it fails
    os.chdir(folder)
    sys.path.insert(0, folder)
    sys.argv = ["main.py"]
    threading.Timer(seconds, os.kill, [os.getpid(), signal.SIGTERM]).start()
    out = io.StringIO()
    out.reconfigure = lambda **_: None
    code = None
    try:
        with contextlib.redirect_stdout(out):
            runpy.run_path("main.py", run_name="__main__")
    except SystemExit as e:
        code = e.code
    text = out.getvalue()
    parts = [line.split() for line in text.splitlines() if line.startswith("MAKEY PART")]
    readings = [json.loads(line) for line in text.splitlines() if line.startswith("{")]
    want = "ok" if present else "MISSING"
    check("it stops cleanly", code == 0, code)
    check(f"every part is {want}", parts and all(p[-1] == want for p in parts), text)
    missing = 0 if present else len(parts)
    check("it gets ready", f"missing={missing}\n" in text and text.count("MAKEY READY") == 1, text)
    check("it keeps going", len(readings) >= 3, text)
    steady = all(r[p[2]]["ok"] is present for r in readings for p in parts)
    check("and nothing changes", steady and "MAKEY LOST" not in text and "MAKEY BACK" not in text, text)
    print(f"{'FAIL' if failed else 'ok  '} {len(parts)} parts {want}, {len(readings)} status lines: {' '.join(p[2] for p in parts)}")
    if present and not failed:
        print("    ", json.dumps(readings[-1]))


def check_packages():
    """Every package lists exactly what it says it needs."""
    from importlib.metadata import requires, version

    from packaging.requirements import Requirement
    from packaging.utils import canonicalize_name

    lock = json.loads((TEMPLATES / "packages.json").read_text())
    for name, p in lock.items():
        try:
            check(f"{name} version", version(name) == p["version"], version(name))
        except ImportError:
            check(f"{name} is installed", False)
            continue
        needs = [Requirement(r) for r in requires(name) or []]
        needs = sorted({canonicalize_name(r.name) for r in needs if not r.marker or r.marker.evaluate({"extra": ""})})
        check(f"{name} needs", needs == p["needs"], needs)
    print(f"ok   {len(lock)} pinned packages list what they need" if not failed else "     packages done")


if __name__ == "__main__":
    mode = sys.argv[1]
    if mode == "drivers":
        sys.path.insert(0, str(TEMPLATES))
        for can_ask in (True, False):
            check_i2c(can_ask)
        check_behaviour()
        check_restarts()
        check_spi()
        check_gpio()
    elif mode == "program":
        check_program(sys.argv[2], sys.argv[3] == "present", sys.argv[4:] != ["pi-5"])
    elif mode == "packages":
        check_packages()
    sys.stdout.flush()
    os._exit(bool(failed))
