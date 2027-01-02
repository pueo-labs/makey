# Roadmap

The aim: describe an idea, and get something you can confidently print, wire, flash and use.

Waves 0 to 8 need no money and no hardware. Wave 9 needs a printer and parts, so it waits for a person.

| Wave | What it delivers | How we know it works |
| --- | --- | --- |
| **0. Honest base** | Free tools installed without root. Real KiCad run on the old examples. Warnings where old checks said too much | `setup-tools.sh` run on this project's own machine; KiCad 10 refused the old boards |
| **1. Parts and design** | 17 parts and 2 controllers from the makers' board files. Automatic addresses, pins, power and cables | 400 random designs either work or say why not. I2C addresses checked against driver source |
| **2. Cases that open** | Two-part case, one screw size, editable CAD, STL and STEP | A separate fit check on the exported mesh, tested by breaking a real case in every way it looks for; sliced by PrusaSlicer |
| **3. Firmware that runs** | PlatformIO project, a driver per part, self-test, room for your own code | Every driver compiled for both controllers, then run in Espressif's emulator with made-up readings (`scripts/check-drivers.sh`). The real drivers and libraries also run against made-up chips that get unplugged (`scripts/check-firmware-host.sh`) |
| **4. Circuit boards** | Hand-solderable carrier board, routed, with files for a board maker | KiCad finds no errors or warnings; every pad read back and compared |
| **5. For agents and people** | Skill, Claude Code plugin, five MCP tools with pictures, offline guide with a 3D view | MCP tests for every new tool; plugin validated; a trial by an agent that had only the skill, with most of its complaints fixed and the rest listed below |
| **6. Try real ideas** | Several different devices built from a sentence each | Three [examples](examples/README.md) pass every check: an air monitor, a lamp with its own circuit board and a stand-up reminder. An agent that had only the skill wrote the last one from one sentence |

| **7. Small wireless nodes** | The XIAO ESP32-C6 (about $4.35 each in threes), cases for boards without screw holes, and `copies`: one program, many numbered boards | The [Radio Ring](examples/radio-ring/firmware/src/ring.h) runs in the emulator, and the real [SeeFi](https://github.com/pueo-labs/SeeFi) finds a make-believe person in its output |
| **8. Raspberry Pi** | Cases for the Pi 5 and Zero 2 W, boards that sit on the 40-pin header, Python programs for all 17 parts, and an installer | [Is It Up](examples/is-it-up/software/app.py) passes every check. Real drivers run against imitation chips, and the installer runs in an Arm copy of Raspberry Pi's system |

## Wave 9: make real ones

- Print a case and measure it. Correct `geometry_basis` values in the parts data.
- The likely first purchase is one Radio Ring node, then a ring of 12 (about $52 of boards) for SeeFi.
- Buy one set of parts, follow the guide and time each step.
- Run each sensor driver on real hardware.
- Order one carrier board and bring it up.

Each needs someone to approve the spending and be at the bench. Until then the README says plainly that no design has been built.

## Later

- More controllers, including a small one and a battery-powered one with a safe charger.
- Settings and updates over Wi-Fi, without a cloud service.
- MCP `2026-07-28`, which drops the handshake, and an interactive 3D view inside chat apps.
- Cases in other shapes: wall-mounted, angled and desk-stand, and a choice of which side each part faces. The trial agent asked for this first.
- Holders or a light window for LEDs, and a light that needs no soldering.
- Suggest an in-stock part when the chosen one is sold out.

## Open issues

- [#5](https://github.com/pueo-labs/makey/issues/5): compare a hosted frontier model on the agent benchmark. Needs approval, because it costs money.
- [#12](https://github.com/pueo-labs/makey/issues/12): have people who did not write the inspection cards try them.

## Earlier milestones

M0 to M3 built the project checker: the evidence report, KiCad and mesh parsers, fabrication bundles, cost estimates, photo measurement and the agent benchmark. Details are in the [release history](https://github.com/pueo-labs/makey/releases) and closed issues.

Two things learned since:

- The example boards in `fixtures/` are test inputs. KiCad 10 cannot open them, and `makey check` now warns about that.
- The cases drawn by `makey sync-cad` are closed boxes with no lid. `makey check` warns about that too. `makey make` replaces them for real builds.
