---
name: makey
description: Local-first idea-to-fabrication hardware workbench skill. Guides agents through off-the-shelf module baseline evaluation, revision-safe manifest updates, independent EDA/CAD/bundle verification, measured photo-to-CAD reconstruction, offline landed cost estimation, and local slicing preview with strict safety and evidence gates.
---

# Makey Hardware Workbench Skill

Use this skill whenever designing, reviewing, reconstructing, verifying, or packaging a low-voltage physical prototype with `makey` (CLI or `makey mcp`).

## Core Rules (Non-Negotiable)

1. **Meet the maker where they are:** Always run `makey plan` (or `makey_plan`) first and compare an off-the-shelf dev-kit baseline (e.g. ESP32-C6-DevKitC-1, ESP32-S3-DevKitC-1) before justifying a custom carrier PCB.
2. **Evidence over claims:** Never declare a design valid from inspection alone. Every change MUST be verified by `makey check` / `makey_check`, and every claim must cite the exact `EvidenceReport` `status`, `diagnostics`, `input_hashes`, and `coverage_limits`.
3. **Respect coverage limits:** `makey check` passing offline means schematic/PCB parity, 2D net-graph pad continuity, pinned datasheet ratings, watertight mesh geometry, port clearance, RF keepout, and export freshness checks passed. It does **NOT** prove KiCad DRC (if `kicad-cli` is absent), RF/EMC compliance, or physical bench behavior.
4. **Never guess unobservable geometry or blind board swaps:** When using `makey reconstruct`, require 3+ calibrated multi-angle views (checking `fiducial_px`/`fiducial_length_mm` against declared `scale_px_per_mm`) plus caliper measurements for all critical features and optional `.stl`/`.3mf`/`.obj`/`.step` reference comparison. If `RECON_UNOBSERVABLE_DIMENSION`, `RECON_SCALE_CALIBRATION_MISMATCH`, or `BOARD_VARIANT_MISMATCH` triggers, ask the user for the missing angle/measurement or board confirmation — never hallucinate dimensions or assume ESP32 family variants share identical footprints or USB-OTG capabilities.
5. **Preview, revision-check, and undo:** Never overwrite `makey.project.json` blindly. Call `makey diff` -> `makey apply --expected-revision <N>` -> `makey check` -> `makey export`. Use `makey undo` if a change regresses checks.
6. **Strict low-voltage & $0 boundary:** Makey refuses mains voltages, high-energy batteries, hazardous actuation, hidden network uploads, automated purchasing, and automated printer dispatch. Separate human approval is mandatory before ordering parts, uploading proprietary CAD to a vendor, flashing hardware, or starting a physical print.

## Standard Workflow

1. **Probe local environment & board catalog:** `makey doctor --json` (or `makey_doctor`) and `makey catalog --json` (or `makey_catalog`)
2. **Inspect & compare alternatives:** `makey inspect --json` and `makey plan --json`
3. **Iterate safely:**
   - Preview edit: `makey diff --patch-json '<json>' --json`
   - Apply with revision guard: `makey apply --expected-revision <N> --patch-json '<json>' --json`
   - If mechanical dimensions changed: `makey sync-cad --json`
4. **Verify independently:** `makey check --json` (fix any `EDA_*`, `CAD_*`, `BUNDLE_*`, or `SAFETY_*` errors before continuing)
5. **Package & preview locally:**
   - `makey export --out bundle --json`
   - `makey estimate --quantity <qty> --json`
   - `makey preview --json`

See [references/evidence-contract.md](references/evidence-contract.md) for exact diagnostic codes and MCP tool mappings.
