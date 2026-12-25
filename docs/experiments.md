# Potential experiments & validated fixtures

All physical prototypes remain `$0` software/offline fixtures unless physical bring-up is separately authorized. No cloud telemetry, personal surveillance, or unconsented uploads.

## Implemented & Verified Software Fixtures

### 1. Fleet Lantern (Tier 1 — Issue #2)
- [baseline-no-pcb](../fixtures/fleet-lantern/baseline-no-pcb/): Off-the-shelf `ESP32-C6-DevKitC-1 v1.2` + onboard GPIO8 RGB LED + watertight diffuser enclosure + synthetic aggregate status firmware (`idle`, `busy`, `done`, `needs_attention`). Verified passing `plan`, `check`, `estimate`, and `preview`.
- [custom-carrier](../fixtures/fleet-lantern/custom-carrier/): Custom carrier PCB (`U1`, `WS2812B` `D1`, `R1`, `C1`, `SW1`) with native `.kicad_sch`, `.kicad_pcb`, RS-274X Gerbers, Excellon drill, BOM/CPL CSVs, `.scad`/`.py`/`.stl`/`.3mf`, and deterministic ZIP bundle (`sha256: ecf6527325a456d1494f2b37416a6c5fe6fd4e5b1498eff6e1e7f09154d84438`).
- Negative controls under [fixtures/fleet-lantern/negatives/](../fixtures/fleet-lantern/negatives/): `open-connection` (`EDA_OPEN_CONNECTION`), `footprint-mismatch` (`EDA_FOOTPRINT_MISMATCH`), `obstructed-port` (`CAD_PORT_OBSTRUCTED`), and `stale-export` (`BUNDLE_STALE_EXPORT`).

### 2. Measured Photo-to-CAD & Board Variant Guard (Issue #1)
- [desk-knob-valid](../fixtures/reconstruct/desk-knob-valid/): 3+ calibrated metric views + caliper dimensions + held-out tolerance verification -> emits editable `part.scad`, watertight `part.stl` / `part.3mf`, `tolerance_coupon.stl`, `dimension_table.json`, and `overlay.svg`.
- [desk-knob-unobservable](../fixtures/reconstruct/desk-knob-unobservable/): Missing rear bore depth -> blocked with `RECON_UNOBSERVABLE_DIMENSION` (zero hallucinated CAD emitted).
- [esp32c6-valid-devkitc1](../fixtures/reconstruct/esp32c6-valid-devkitc1/) vs [esp32c6-blind-variant-swap](../fixtures/reconstruct/esp32c6-blind-variant-swap/): Confirms `51.80 x 25.40 mm` `DevKitC-1 v1.2` and catches `48.26 mm` `DevKitM-1` swapped blindly (`BOARD_VARIANT_MISMATCH`).

### 3. Modular Desk Console (Tier 2 — Issue #5)
- [tier2-desk-console](../fixtures/benchmarks/tier2-desk-console/): `ESP32-S3-DevKitC-1` (real USB-OTG supporting serial + optional TinyUSB MIDI) + SSD1306 0.96" I2C OLED + EC11 rotary encoder + 3 status LEDs + exposed debug header + two-piece enclosure specs. Verified with 2 injected Tier 2 defects ([oled-i2c-open](../fixtures/benchmarks/tier2-negatives/oled-i2c-open/), [voltage-rating-violation](../fixtures/benchmarks/tier2-negatives/voltage-rating-violation/)).
- Offline baseline scorecard ([baseline-scorecard.md](benchmarks/baseline-scorecard.md)): `13/13` gates passing (`5/5` positive, `8/8` injected defects caught) at `$0.00` inference cost.

## Future Experiment Concepts (Unbuilt)
- **Numinous math dial:** Serial knob/button parameter dial (ESP32-C6 native USB serial prototype once host app mapping is proven).
- **Viben desktop controller:** Mapped serial or class-compliant USB MIDI controller building on the verified `ESP32-S3-DevKitC-1` USB-OTG profile (`C6` USB-Serial/JTAG cannot expose USB MIDI).
- **Mochi breakfast/dinner reminder & Annex pier lantern:** Enclosure ergonomics and opt-in local ambient object studies (no automated feeding, surveillance, or private Annex connection during initial tests).

## Comparative Evaluation Protocol
`makey bench` freezes requirements, BOM, tolerances, and independent checks so a local model checkpoint (e.g., Qwen-family), an explicitly authorized frontier harness, and the deterministic baseline can be compared honestly on equal acceptance gates, defect discovery, runtime, rework, and explicit unknowns.
