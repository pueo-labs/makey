# Writing app.cpp

`app_setup()` runs once after the parts start. `app_loop()` runs after every part has been updated, at most 200 times a second. Reading the parts takes time too: with a screen, CO2 sensor and knob it is about 120 times, and with 11 parts about 80, if your own code is quick. Never count loops to measure time. Parts are global objects named by their `id`.

```cpp
#include "hardware.h"

void app_setup() {}

void app_loop() {
  static uint32_t drawn = 0;
  if (millis() - drawn < 250) return;
  drawn = millis();

  bool stuffy = air.co2_ppm > 1000;
  screen.clear();
  screen.centered(air.co2_ppm ? String(air.co2_ppm) : String("--"), 8, 4);
  screen.centered(!air.ok ? "check CO2 cable" : stuffy ? "open a window" : "air is fine", 50, 1);
  screen.show();
}
```

- Never use `delay()` for more than a few milliseconds. Use `millis()` and static variables.
- `screen.show()` takes about 25 ms. Draw 4 or 5 times a second, not every loop.
- Read `clicked`, `turned` and `swipe` before any early `return`. They are true for one loop only. Button taps during a slow loop are kept and given one per loop; taps on the knob can still be missed.
- Handle missing readings, as described below.
- The screen is 128 x 64. Size 1 text is 6 x 8 pixels a letter, so 21 letters fit; size 2 fits 10; size 3 fits 7.
- Use `MAKEY_SIMULATED` to shorten long timers in the test run: `uint32_t every = MAKEY_SIMULATED ? 200 : 60000;`.
- `screen.canvas` takes any Adafruit GFX call: `drawLine`, `fillRect`, `drawCircle`, `drawBitmap`.
- `glow.brightness(1.0)` is already the safe limit for USB power. Never call `glow.strip.setBrightness`.
- Wi-Fi and Bluetooth need `"wireless": true` in the build file. They compile but cannot connect in the emulator. Keep the device working without a network, and never put a password in the code; ask the person how they want to set it.

Build with `makey make --skip-case --skip-carrier`. Compiler errors are listed under the failed check. `build/firmware/emulator.log` has what the program printed, except screen contents; use `Serial.println` to debug.

## When a part does not answer

Cables come loose. Makey notices within about a second, sets `part.ok` to false and clears the reading. It keeps looking, and when the part is back it starts it again and `ok` is true. Your program only has to show it, so that nobody trusts an old number.

| Part | Without a reading |
| --- | --- |
| `co2` | `co2_ppm` is 0, the others `NAN`. Also for 6 seconds after every start |
| `climate`, `light`, `motion`, `tilt` | `NAN` |
| `distance` | `mm` is -1. Also when nothing is in range, so check `ok` |
| `uv` | `raw` is -1 |
| `clock` | `set` is false |
| `knob` | `position` stays and goes on from there; `turned` is 0 |

- Comparing with `NAN` is always false: `sun.lux < 15` and `sun.lux > 15` both are. Test `isnan(sun.lux)` or `sun.ok` first.
- Do not save a setting or learn a level from a part that is not `ok`.
- Parts on plain wires (`button`, `presence`, `leds`, `buzzer`) cannot be checked. Their `ok` is always true.
- Setting a part up again can hold the loop for up to 0.2 s.

## The clock

`clock` knows the time only after someone sets it. Until then `hour.set` is false, and it is false again if the coin cell runs out. Show that instead of a time:

```cpp
String text = !hour.ok ? "check clock" : !hour.set ? "set the time" : String(hour.now.hour()) + ":" + String(hour.now.minute());
```

The person types `time 2027-01-01 09:00:00` in the serial monitor, with their own date and time. It has no time zones or daylight saving.

## The serial monitor

- `status` shows which parts answer. Makey also prints this at power-on and when a monitor connects.
- `time 2027-01-01 09:00:00` sets the clock, and `time` shows it.
- Anything else goes to `void app_command(const char *line)`, if you write one in `app.cpp`. Do not read `Serial` yourself.

Set `status_lines = false` if another program reads the serial port. Then only a typed command is answered.

## Play out a story in the test run

The test run lasts about 20 seconds with made-up readings that wander. To see every state of your device, add `app_simulate` to `app.cpp`. It runs before each `app_loop()`, only in the test run, and overrides the made-up readings.

```cpp
void app_simulate(uint32_t ms) {
  air.co2_ppm = ms < 6000 ? 700 : 1500;      // the room gets stuffy
  dial.turned = 0;                           // nobody touches the knob...
  dial.clicked = sim_at(12000);              // ...until a press 12 s in
  if (sim_at(3000)) sim_snapshot("fine");
  if (sim_at(9000)) sim_snapshot("stuffy");
  if (sim_at(13000)) sim_snapshot("graph");
}
```

- `sim_at(t)` is true for one loop, `t` milliseconds in. Keep the story under 18 seconds.
- `sim_snapshot("name")` saves the next picture the program shows, up to 8. Leave half a second between them. They appear as `build/firmware/screen-1.png` and so on, with their names in the output and the guide.
- Include the awkward states: first start, a pulled cable (`if (ms > 15000) air.lose();`, which also clears the reading), the alert, and after the alert.

## Many copies of one device

With `"copies": 12`, `hardware.h` gives you `UNITS` (12) and `unit`, this board's number from 0 to 11, or -1 until the person types `unit 3` in the serial monitor. In the test run `unit` is 0. The emulator has no radio, so keep the messages between boards in plain C++ that can also be tested alone. `examples/radio-ring` shows how. Call `WiFi.setSleep(false)` before `WiFi.mode()`, or the radio sleeps and misses messages. Never print from a task that keeps time: a full serial port can stop it for seconds.
