---
name: makey
description: Turns an idea for a small electronic device into things a person can make, such as a printable case, tested ESP32 firmware or Raspberry Pi software, wiring or a circuit board, a shopping list and a build guide, each checked by real CAD, compiler, emulator, slicer and KiCad. Use when someone wants to build a gadget, sensor, display, desk toy, controller, alarm or lamp, asks for an enclosure or firmware for one, or works with makey.build.json or makey.project.json.
---

# Makey

Makey turns a short list of parts into a case, firmware, wiring and guide, then has real tools check them. You choose the parts and write what the device does. Makey works out addresses, pins, power, cables and geometry, so do not write those by hand.

## Build an idea

1. **Settle what it does.** Say back in one sentence what it senses, shows and lets someone control. Ask only if a missing answer changes the parts.
2. **Pick parts:** `makey parts [words]`. Use the fewest that do the job. Prefer parts joined by a cable over ones that need soldering, and parts in stock. Use an ESP32 unless the idea needs Linux, such as a camera, big libraries or heavy network work: a Raspberry Pi costs more, draws more and boots slowly.
3. **Start in an empty folder:**
   ```bash
   makey new "Window Minder" --idea "Tells me when to open a window" --with screen=oled-1.3 --with air=co2 --with dial=knob
   makey make --plan
   ```
   Show the person the parts, cost and notes before going further. To change the design, edit `makey.build.json` (see [references/build-file.md](references/build-file.md)).
4. **Build:** `makey make`. The first firmware build takes several minutes.
5. **Write the behaviour** in `firmware/src/app.cpp`, or `software/app.py` on a Raspberry Pi. The starter only shows readings. Add `app_simulate()` to act out a typical day, so every screen and alert is exercised and pictured. Read `firmware/src/parts.h` for what each part offers. Use [references/app-code.md](references/app-code.md) for patterns and limits. The Python side has the same parts, fields and test story; what differs is in [references/raspberry-pi.md](references/raspberry-pi.md).
6. **Check again:** `makey make --skip-case --skip-carrier` while working on code. At the end add `how_to_use` to `makey.build.json` and run a full `makey make`.
7. **Look at the results.** Open `build/preview.png` and `build/firmware/screen-*.png` as images. Passing checks do not tell you that text is cut off or a layout is ugly.
8. **Hand over** `build/guide.html`. It holds the shopping list, 3D view, print settings, wiring and assembly steps.

With the MCP server the same steps are `makey_parts`, `makey_design`, `makey_make`, `makey_code` and `makey_view`.

## Report honestly

- `makey make` exits 0 only if every check ran and passed. `skip` means not checked; say so. `scripts/setup-tools.sh` in the Makey repository installs missing tools.
- Fix the cause of a failed check. Never edit generated files in `build/`, `hardware.*` or `parts.h`; they are replaced each time.
- The emulator feeds your program made-up readings. It proves the program starts and runs, not that a sensor works. Nobody has built the device yet, so say that.
- Prices and stock are a dated snapshot.

## Limits

- USB-powered, low-voltage devices only. Refuse mains power, heaters, motors that can hurt someone, medical or safety uses, and bare lithium cells.
- Never order, upload, print or flash without the person asking for that step.
- The case is a flat box and everything that looks, shows or turns is on its lid. If a sensor must face a person, say how to stand the box up.
- LEDs, the presence sensor and the buzzer sit outside the case on wires, with no holder.
- If no part fits, say so and offer the nearest thing that works. Do not invent a part.

## Other jobs

For hand-written KiCad boards (`makey.project.json`), checking existing files, or measuring an object from photos, read [references/project-checks.md](references/project-checks.md). Its codes are in [references/evidence-contract.md](references/evidence-contract.md).
