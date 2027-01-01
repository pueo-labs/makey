# Potential experiments & test fixtures

> The KiCad files in these fixtures are inputs for testing the checker. KiCad 10 cannot open them, their cases have no lid, and nothing should be made from them. For something to build, use [`makey make`](build-flow.md).

All physical prototypes remain `$0` software/offline fixtures unless physical bring-up is separately authorized. No cloud telemetry, personal surveillance, or unconsented uploads.

## Implemented & Verified Software Fixtures

### 1. Fleet Lantern (Tier 1, Issue #2)
- [baseline-no-pcb](../fixtures/fleet-lantern/baseline-no-pcb/): Off-the-shelf `ESP32-C6-DevKitC-1 v1.2` + onboard GPIO8 RGB LED + watertight diffuser enclosure + synthetic aggregate status firmware (`idle`, `busy`, `done`, `needs_attention`). Verified passing `plan`, `check`, `estimate`, and `preview`.
- [custom-carrier](../fixtures/fleet-lantern/custom-carrier/): Custom carrier PCB (`U1`, `WS2812B` `D1`, `R1`, `C1`, `SW1`) with footprint-local `.kicad_pcb`, `.kicad_sch`, RS-274X Gerbers, Excellon drill, BOM/CPL CSVs, synced `.scad`/`.py`/`.stl`/`.3mf`, vendor JLCPCB/PCBWay profiles, and deterministic ZIP bundle (`sha256: eaf87c3fe366cf7037fa2a5b9611f24730f145cb199bd8bf1056faa5397d7b51`). Also verified live on Windows with headless `bambu-studio` CLI (`slicer_backend="bambu-studio-cli"`, `77 min`, `wall_loops=2`, `infill_percent=20`, `SLICER_PRINTABILITY_WARNING`, `print_dispatched=false`) and on `ubuntu-latest` CI with real `openscad` and `freecadcmd` (`fab/enclosure/enclosure.step` inside ZIP).
- Negative controls under [fixtures/fleet-lantern/negatives/](../fixtures/fleet-lantern/negatives/): `open-connection` (`EDA_OPEN_CONNECTION`), `footprint-mismatch` (`EDA_FOOTPRINT_MISMATCH`), `obstructed-port` (`CAD_PORT_OBSTRUCTED`), and `stale-export` (`BUNDLE_STALE_EXPORT`).

### 2. Measured Photo-to-CAD & Board Variant Guard (Issue #1)
- [desk-knob-valid](../fixtures/reconstruct/desk-knob-valid/): 3+ calibrated metric views + caliper dimensions + held-out tolerance verification (with optional `.stl`/`.3mf`/`.obj`/`.step` reference comparison & `fiducial_px` calibration) -> emits editable `part.scad`, FreeCAD `part.py` (plus real `part.step` in `ubuntu-latest` CI), watertight `part.stl` / `part.3mf`, `tolerance_coupon.stl`, `dimension_table.json`, and `overlay.svg`.
- [desk-knob-unobservable](../fixtures/reconstruct/desk-knob-unobservable/): Missing rear bore depth -> blocked with `RECON_UNOBSERVABLE_DIMENSION` (zero hallucinated CAD emitted).
- [esp32c6-valid-devkitc1](../fixtures/reconstruct/esp32c6-valid-devkitc1/) vs [esp32c6-blind-variant-swap](../fixtures/reconstruct/esp32c6-blind-variant-swap/): Confirms `51.80 x 25.40 mm` `DevKitC-1 v1.2` and catches `48.26 mm` `DevKitM-1` swapped blindly (`BOARD_VARIANT_MISMATCH`).

### 3. Modular Desk Console (Tier 2, Issue #5)
- [tier2-desk-console](../fixtures/benchmarks/tier2-desk-console/): `ESP32-S3-DevKitC-1` (real USB-OTG supporting serial + optional TinyUSB MIDI) + SSD1306 0.96" I2C OLED + EC11 rotary encoder + 3 status LEDs + exposed debug header + two-piece enclosure specs. Verified with 2 injected Tier 2 defects ([oled-i2c-open](../fixtures/benchmarks/tier2-negatives/oled-i2c-open/), [voltage-rating-violation](../fixtures/benchmarks/tier2-negatives/voltage-rating-violation/)).
- Offline baseline scorecard ([baseline-scorecard.md](benchmarks/baseline-scorecard.md)): `13/13` gates passing (`5/5` positive, `8/8` injected defects caught) at `$0.00` inference cost; scripted MCP repair smoke harness (`scripts/run_agent_bench.py --smoke-test`) passes `5/5` qualified gates on `tier2-repair-voltage-rating`, and live `$0.00` local model trials (`Qwen4-35B-A3B-UD-IQ4_XS`, `qwen3.8:27b`, `gemma4:26b`) each pass `2/4` tasks with zero false passes. See [comparative-scorecard.md](benchmarks/comparative-scorecard.md).

## Future Experiment Concepts (Unbuilt)
- **Numinous math dial:** Serial knob/button parameter dial (ESP32-C6 native USB serial prototype once host app mapping is proven).
- **Desktop MIDI controller:** Mapped serial or class-compliant USB MIDI controller building on the verified `ESP32-S3-DevKitC-1` USB-OTG profile (`C6` USB-Serial/JTAG cannot expose USB MIDI).
- **Pet meal reminder & ambient lantern:** Enclosure ergonomics and opt-in local ambient object studies (no automated feeding, surveillance, or private service connection during initial tests).

## Comparative Evaluation Protocol
`makey bench` freezes requirements, BOM, tolerances, and independent checks so a local model checkpoint (e.g., Qwen-family), an explicitly authorized frontier harness, and the deterministic baseline can be compared honestly on equal acceptance gates, defect discovery, runtime, rework, and explicit unknowns.
