# Raspberry Pi

For the boards `pi-5` and `pi-zero-2w`, Makey writes a Python program instead of
ESP32 firmware. It is in `software/`. You edit one file, `app.py`.

No part of this has run on a real Raspberry Pi yet. What has been checked, and
how, is at the end of this page.

## Put it on the Pi

You need 64-bit Raspberry Pi OS based on Debian 13 (Trixie), Desktop or Lite.
Write it with Raspberry Pi Imager. In the Imager settings, choose a user name,
your Wi-Fi, and turn on SSH.

Connect the parts as the guide shows, with the Pi unplugged. Then, from your
computer, in the project folder:

```sh
scp -r software pi@raspberrypi.local:
ssh pi@raspberrypi.local
bash software/install.sh
```

Use your own user name and the Pi's own name if you changed them.

`install.sh` runs on the Pi as your normal user. It asks for sudo only for these:

- turn on I2C and SPI, if your parts need them
- add missing system packages
- let your user reach the pins
- on a Zero 2 W with LEDs, set `core_freq_fixed=1`, because the LED signal
  depends on a clock that otherwise changes speed
- let the program start before anyone logs in

The Python packages go into `software/.venv`. Their versions are exact, and each
download is compared with a checksum. Then the program is installed as a user
service, so it runs without root and starts with the Pi. If a restart is needed,
the script says so. You can
run it again at any time.

Copying the folder again replaces `app.py` on the Pi. Edit it in one place, either
here or there.

## Everyday commands

Your service is called `makey-` and the short name of your project.

```sh
journalctl --user-unit makey-my-thing -f       # see what it says
systemctl --user restart makey-my-thing        # after editing app.py
systemctl --user stop makey-my-thing           # stop it until the next start
bash software/install.sh --remove              # stop it for good
```

If you made several copies of the device, tell each Pi its number: `bash
software/install.sh --unit 3`.

## Edit app.py

`app.py` is yours. `makey make` writes it once and leaves it alone as soon as you
change it. Everything else in `software/` is written again every time.

```python
from hardware import *

limit = load_setting("limit", 1000)


def app_loop():
    global limit
    if dial.turned:
        limit += 50 * dial.turned
        save_setting("limit", limit)
    screen.clear()
    screen.centered(f"{air.co2_ppm} ppm", 10, 2)
    screen.centered("open a window" if air.co2_ppm > limit else "fine", 40)
    screen.show()
```

- `app_loop()` runs about 100 times a second. Do not wait in it. Compare
  `millis()` instead.
- `app_setup()` is optional and runs once.
- Parts have the names from your build file. Their fields are the same as in the
  ESP32 version, and are described at the top of each file in
  `software/makey_parts/`.
- `part.ok` is False while a part does not answer. Its readings go back to
  "unknown" and it is tried again every 2 seconds. The program keeps running.
- `number(value, digits)` gives text, or `--` while there is no reading.
- `screen.canvas` is a Pillow drawing, for lines, boxes and pictures.
- To use another Python package, put it in `software/my-requirements.txt` and run
  `install.sh` again.

## Test without a Pi

`makey make` checks `app.py` for mistakes, then runs the whole program for 20
seconds of made-up time. To play out a story, add `app_simulate`:

```python
def app_simulate(ms):
    air.co2_ppm = 600 if ms < 8000 else 1400
    dial.turned = 1 if sim_at(5000) else 0
    if sim_at(10000):
        sim_snapshot("too-high")
```

The pictures are the exact pixels the screen would get. Waiting is skipped, so
this takes a few seconds.

Your program runs on your computer here, so Makey limits it: no network, no
reading outside `software/` and the system's own files, and none of your
environment variables. This needs Linux 5.13 or later with Landlock. Where that
is missing, the program runs with your own rights and the report says so. It
guards against mistakes and prying, though it can still see whether a file exists and
how big it is. It is not built to hold a determined
attacker, so read a program from someone else before you run it.

This needs `scripts/setup-tools.sh pi` once. After that it works offline.

## What is checked, and what is not

`makey make` checks that:

- every file is valid Python 3.13, and the names, part fields and imports in
  `app.py` exist
- the program starts, runs and keeps running with made-up readings

Makey's own scripts also check, for every driver:

- `scripts/check-pi-drivers.sh` runs the real drivers and the real libraries
  against imitation chips. Readings must come out right, parts that are unplugged
  must be noticed and found again, the screen must show the right pixels, and the
  LED signal must have the right pulses.
- `scripts/check-pi-install.sh` runs `install.sh` in a 64-bit Arm copy of Debian
  13 with Raspberry Pi's packages.

Nobody has checked:

- anything on a real Pi, with real parts and real wires
- the real pins: `lgpio` loads, but has not switched a pin here
- the LED signal on a real strip. The Pi sends 3.3 V, so the board lowers the LED
  supply to about 4.3 V to match. With your own wiring, add that diode
- the knob on a Zero 2 W. Its chip sometimes asks the Pi to wait, and the Zero's
  I2C hardware has a known fault with that. If the knob comes and goes, this is
  the first thing to suspect

If something is off, run the program by hand and read what it prints: `MAKEY PART
... MISSING` names the part, and the line above it says why.
