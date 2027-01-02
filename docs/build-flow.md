# How a build works

`makey make` reads `makey.build.json` and does the following. Nothing in the design depends on a language model, so the same file gives the same design.

1. **Design.** Chooses the controller, gives each part an I2C address or pins, and adds up the worst-case current. The 3.3 V regulator must stay under 600 mA. If a computer's USB port (500 mA) is not enough, the guide asks for a 1 A charger. Wi-Fi counts only when `wireless` is set, and firmware that uses it without that is refused. A design that cannot work is refused with the reason. Buttons never land on pins that are read at reset, cannot be pulled up, or drive an on-board LED.
2. **Case.** Places parts and writes `case.json`. A short [build123d](https://build123d.readthedocs.io) script turns that into a base and lid. One screw type is used throughout: M2 x 6 mm self-tapping.
3. **Fit check.** Loads the exported STL files and tests them against the real parts, with code that shares nothing with the case generator. It looks for collisions, a blocked path into the case, missing posts or screw holes, a USB plug that cannot pass, and covered openings.
4. **Firmware**, or for a Raspberry Pi a [Python program](raspberry-pi.md). For an ESP32, writes a PlatformIO project with fixed library versions. `hardware.*` and `parts.h` are generated. `app.cpp` is yours.
5. **Test run.** Compiles a second copy in which parts return made-up readings, and runs it in Espressif's emulator. It must start every part, keep its main loop going and not restart. The emulated watchdog is off, because it fires when the computer is busy; regular status lines are required instead. Screens are captured as pictures. An optional `app_simulate()` in `app.cpp` acts out a story, so each state can be pictured by name.
6. **Carrier board**, only if a part needs wires. Makey writes the schematic and board, Freerouting draws the tracks, and KiCad runs its electrical, design-rule and schematic-match checks. The finished board is read back and every pad compared with the plan. Any warning fails the check.
7. **Guide.** Everything above in one page.

## Where the numbers come from

[`tools/catalog/build_catalog.py`](../tools/catalog/build_catalog.py) reads the maker's board files at a fixed commit and takes the outline, mounting holes, connector positions and header pins from them. Each part records the file, commit and SHA-256. Pin numbers are compared with the Arduino core's own definitions.

Heights, lid gaps and openings are not in those files. They are set by hand, and `geometry_basis` says what each is based on. Treat them as the first thing to measure on a real build.

Prices and stock come from the maker's product data on `catalog_date`.

## Adding a part

1. Add an entry to `CURATED` in `build_catalog.py`, with its product number, board file, I2C addresses and current.
2. Add a driver in `crates/makey-core/templates/fw/`, with a real and a simulated version. An I2C driver extends `I2cPart` and fills in `start()`, `poll()` and `forget()`; the rest, such as noticing a pulled cable, is shared. List it in `firmware.rs` with an exact library version.
3. Run the script, then `cargo test`. The tests place the new part in hundreds of random builds.
4. Add it to a set in [`scripts/check-drivers.sh`](../scripts/check-drivers.sh) and run that. It compiles every driver for both Feather controllers and runs each in the emulator.
5. Add a made-up version of its chip to `scripts/firmware-host/` and run [`scripts/check-firmware-host.sh`](../scripts/check-firmware-host.sh). It runs the real driver and library on your computer and pulls the cable at every moment.

Parts with a display need `face: "bottom"` if the display is on the back of the board file, or the case will be mirrored.

## What is not checked

- Whether a printed case fits. Printers vary, and no design has been printed yet.
- Sensor accuracy, radio range, heat and wear.
- Real I2C traffic. The emulator does not simulate these parts.
- Temperature sensors inside the case read high because the controller warms the air.
