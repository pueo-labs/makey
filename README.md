# Makey

Have an idea for a small gadget? Makey turns it into things you can make: a printable two-part case, working firmware, wiring or a circuit board, a shopping list and a step-by-step guide. Then it checks each one with the real tools an engineer would use.

It runs on your own computer, costs nothing, needs no account and never orders, uploads or prints anything.

```bash
makey parts temperature screen
makey new "Window Minder" --idea "Tells me when to open a window" \
      --with screen=oled-1.3 --with air=co2 --with dial=knob
makey make
```

Open `build/guide.html` when it finishes. The program it starts with only shows readings; an agent, or you, writes what the device should do.

## What you get

| File | What it is |
| --- | --- |
| `build/guide.html` | One offline page: shopping list, 3D view you can open and turn, wiring, print settings, assembly |
| `build/case/base.stl`, `lid_print.stl` | The case, ready to slice. STEP files and the editable build123d script are beside them |
| `firmware/src/app.cpp`, or `software/app.py` on a Raspberry Pi | What your device does. This file is yours and is never overwritten |
| `build/carrier/` | A KiCad board and a zip for a board maker, only when a part needs wires |
| `build/report.json` | Every check, with what was not checked |

## How it is checked

| Check | Done by |
| --- | --- |
| Addresses, pins and power do not clash | Makey, using pin data from the makers' board files |
| The case opens, parts go in, screws bite, openings are clear | Makey, measuring the exported STL |
| The case prints without supports | PrusaSlicer |
| The firmware compiles and runs | PlatformIO, then Espressif's ESP32 emulator, with made-up sensor readings. Raspberry Pi programs are checked and run on your computer the same way |
| The board is connected, routable and makeable | KiCad's electrical and design-rule checks, routed by Freerouting |

A check that did not run is reported as skipped, never as passed. No check replaces building it: **nobody has built one of these designs yet**. The guide has you test the electronics on the table before closing the case.

## Install

Needs Rust, and Linux x86-64 for the full set of checks.

```bash
git clone https://github.com/pueo-labs/makey && cd makey
cargo install --path crates/makey-cli
scripts/setup-tools.sh        # no root; installs into ~/.local/share/makey
makey doctor                  # shows what was found
```

`setup-tools.sh` needs `uv` (or Python 3.12) and `podman`, and about 6 GB. Without it Makey still writes the design, firmware source and guide, and marks the checks as skipped.

## Use it with an AI agent

Describe the idea and let the agent pick parts, write the code and run the checks.

- **Claude Code:** `/plugin marketplace add pueo-labs/makey`, then `/plugin install makey@makey`
- **Any agent that reads skills:** copy [skills/makey](skills/makey/SKILL.md)
- **Any MCP client:** run `makey --project-root <folder> mcp`

Agents can look at pictures of the case, the circuit board and the emulated screen, so they can see what they made.

## What it can build today

USB-powered devices using two ESP32 Feather boards and 17 parts, or rings of small wireless nodes on the XIAO ESP32-C6, or a [Raspberry Pi 5 or Zero 2 W](docs/raspberry-pi.md) with a board of your own on its header. The parts: screens, a knob, buttons, light, UV, distance, gesture, motion, tilt, temperature, humidity and CO2 sensors, a clock, haptics, a buzzer, LEDs and a presence sensor. Run `makey parts` for the list. [Adding a part](docs/build-flow.md#adding-a-part) takes the maker's board file and a short entry.

It does not do mains power, batteries, motors that move things, or safety-critical devices.

## Also included

Makey can check hand-written KiCad projects, compare a part with measurements from photos, estimate cost and package fabrication files. See [project checks](docs/architecture.md#project-checks).

## More

- [Examples](examples/README.md): five ideas with their programs
- [How a build works](docs/build-flow.md)
- [Roadmap](ROADMAP.md)
- [Architecture](docs/architecture.md), [security](docs/security.md) and [decisions](docs/adr)
- [What others are doing](docs/research.md) and [tool choices](docs/tooling-evaluation.md)
- [Agent benchmarks](docs/benchmarks/comparative-scorecard.md)

[MIT License](LICENSE). Board outlines, hole positions and pin data come from Adafruit's published board files, CC BY-SA; see [the parts data](crates/makey-core/data/parts.json) for each source.
