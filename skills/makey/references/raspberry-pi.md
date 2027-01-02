# Programs for a Raspberry Pi

With `"board": "pi-zero-2w"` or `"pi-5"`, Makey writes Python in `software/`. Edit only `software/app.py`. `makey_parts/` describes every part at the top of its file, and the field names are the same as in C++.

```python
from hardware import *

limit = load_setting("limit", 1000)   # survives power loss


def app_loop():                       # up to 100 times a second; never sleep here
    global limit
    if dial.turned:
        limit += 50 * dial.turned
        save_setting("limit", limit)
    screen.clear()
    screen.centered(number(air.temperature_c, 1) + " C" if air.ok else "check air", 20, 2)
    screen.show()


def app_simulate(ms):                 # test run only
    air.co2_ppm = 600 if ms < 8000 else 1400
    if sim_at(10000):
        sim_snapshot("too-high")
```

- Anything slow, such as a web request, goes in a `threading.Thread(daemon=True)`. Start it in `app_setup()` inside `if not SIMULATED:`, since the test run has no network. `examples/is-it-up` shows how.
- Other Python packages go in `software/my-requirements.txt`. The test run does not have them, so import them inside `if not SIMULATED:`.
- `part.ok` is False while a part does not answer. Show that, and never an old reading.
- The person copies `software/` to the Pi and runs `bash software/install.sh`. Never run it yourself unless they ask you to.
- No camera, microphone or audio parts are in the catalog yet. A USB one can be used from `app.py`, but Makey does not plan its space or power.
