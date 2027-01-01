# Writing app.cpp

`app_setup()` runs once after the parts start. `app_loop()` runs about 100 times a second, after every part has been updated. Parts are global objects named by their `id`.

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
  screen.centered(stuffy ? "open a window" : "air is fine", 50, 1);
  screen.show();
}
```

- Never use `delay()` for more than a few milliseconds. Use `millis()` and static variables.
- Read `clicked`, `turned` and `swipe` before any early `return`. They are true for one loop only.
- Handle missing readings: `co2_ppm` is 0, distances are -1 and temperatures are `NAN` until the first reading. `part.ok` is false if the part did not answer.
- The screen is 128 x 64. Size 1 text is 6 x 8 pixels a letter, so 21 letters fit; size 2 fits 10; size 3 fits 7.
- Use `MAKEY_SIMULATED` to shorten long timers in the test run: `uint32_t every = MAKEY_SIMULATED ? 200 : 60000;`.
- `screen.canvas` takes any Adafruit GFX call: `drawLine`, `fillRect`, `drawCircle`, `drawBitmap`.
- `glow.brightness(1.0)` is already the safe limit for USB power. Never call `glow.strip.setBrightness`.
- Wi-Fi and Bluetooth need `"wireless": true` in the build file. They compile but cannot connect in the emulator. Keep the device working without a network, and never put a password in the code; ask the person how they want to set it.

Build with `makey make --skip-case --skip-carrier`. Compiler errors are listed under the failed check. `build/firmware/emulator.log` has what the program printed, except screen contents; use `Serial.println` to debug.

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
- Include the awkward states: first start, a missing part (`air.ok = false`), the alert, and after the alert.

## Many copies of one device

With `"copies": 12`, `hardware.h` gives you `UNITS` (12) and `unit`, this board's number from 0 to 11, or -1 until the person types `unit 3` in the serial monitor. In the test run `unit` is 0. The emulator has no radio, so keep the messages between boards in plain C++ that can also be tested alone. `examples/radio-ring` shows how.

Set `status_lines = false` if another program reads the serial port.
