# Is It Up
# Idea: A small light that tells me when my website or something at home stops answering
#
# Put your own addresses here. https:// and http:// pages must load without an
# error. tcp:// only has to accept a connection, which suits routers and printers.
WATCH = [
    ("Internet", "https://one.one.one.one"),
    ("Website", "https://example.com"),
    ("Router", "tcp://192.168.1.1:80"),
]
EVERY_S = 30  # between checks of the same address
TRIES = 3     # this many failures in a row mean it is down
START_S = 60  # the Wi-Fi may need this long after power-on, so failures wait

import socket
import threading
import time
import urllib.request
from urllib.parse import urlsplit

from hardware import *

misses = [None] * len(WATCH)  # failures in a row; None until the first answer
down_since = [0] * len(WATCH)
was_down = set()
muted = False
drawn = lit = -1000


def answers(address):
    try:
        if address.startswith("tcp://"):
            where = urlsplit(address)
            socket.create_connection((where.hostname, where.port), timeout=8).close()
        else:
            ask = urllib.request.Request(address, headers={"User-Agent": "is-it-up"})
            urllib.request.urlopen(ask, timeout=8).close()
        return True
    except Exception:  # refused, too slow, an error page, a garbled reply, a mistyped address
        return False


def watch(i):
    """Runs beside the main loop, because a dead address takes seconds to fail."""
    while True:
        if answers(WATCH[i][1]):
            misses[i] = 0
        elif misses[i] is not None or millis() > START_S * 1000:
            misses[i] = (misses[i] or 0) + 1
        n = misses[i]
        time.sleep(EVERY_S if n == 0 or n is not None and n >= TRIES else 5)


def app_setup():
    if not SIMULATED:
        for i in range(len(WATCH)):
            threading.Thread(target=watch, args=(i,), daemon=True).start()


def app_loop():
    global was_down, muted, drawn, lit
    down = {i for i, n in enumerate(misses) if n is not None and n >= TRIES}
    waiting = None in misses

    for i in down - was_down:
        down_since[i] = millis()
    if down - was_down and not muted:
        beeper.beep(880, 400)
    if quiet.clicked and down:
        muted = not muted
    if not down:
        muted = False
    was_down = down

    if millis() - lit > 50:
        lit = millis()
        if down:
            # A slow blink: seen from across the room, and not only by its colour.
            on = millis() % 1600 < 1000
            glow.brightness(0.08 if muted else 0.7 if on else 0.15)
            glow.fill(255, 20, 0)
        else:
            glow.brightness(0.15)
            glow.fill(*((60, 60, 60) if waiting else (0, 160, 60)))
        glow.show()

    if millis() - drawn > 250:
        drawn = millis()
        draw(down, waiting)


def draw(down, waiting):
    screen.clear()
    if not down:
        screen.centered("checking" if waiting else "All up", 18, 2 if waiting else 3)
        screen.centered(f"{len(WATCH)} watched", 52)
    else:
        rows = sorted(down)
        i = rows[millis() // 3000 % len(rows)]
        name = WATCH[i][0]
        minutes = (millis() - down_since[i]) // 60000
        screen.centered("DOWN" if len(rows) == 1 else f"{len(rows)} DOWN", 2, 2)
        screen.centered(name[:21], 26, 2 if len(name) <= 10 else 1)
        age = "just now" if minutes < 1 else f"for {minutes} min"
        screen.centered(age + (", quiet" if muted else ""), 50)
    screen.show()


def app_simulate(ms):
    """A test day: everything answers, the website goes, then the router too."""
    quiet.clicked = sim_at(13000)
    if ms < 2000:
        misses[:] = [None] * len(WATCH)
    else:
        misses[:] = [0, 5 if 6000 < ms < 17000 else 0, 5 if 10000 < ms < 17000 else 0]
    for at, name in ((1000, "starting"), (4000, "all-up"), (7000, "one-down"),
                     (11000, "two-down"), (14500, "quiet"), (18500, "back")):
        if sim_at(at):
            sim_snapshot(name)
