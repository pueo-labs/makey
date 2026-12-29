# Roadmap

Status: **Public MIT release (`v0.5.0`) with offline workbench core, keyed partial manifest patches and offline benchmark comparison (`#16`), STL isometric preview, exploded schematic, and diagnostic fallback inspection cards (`#17`), `ubuntu-latest` OpenSCAD/FreeCAD CI checks, real local `bambu-studio` CLI slicing, `.obj`/`.step` + fiducial photo-to-CAD, qualified requirement-enforcing benchmark grading, and `$0` live local comparative runs (`Qwen4-35B-A3B`, `qwen3.8:27b`, `gemma4:26b`) verified; physical bench bring-up, hardware purchases, and authorized frontier comparative trials remain gated on explicit authorization.**

## Keyed partial patches and inspection cards in 0.5.0

- Added keyed partial manifest patch support and offline benchmark comparison (`#16`).
- Added STL isometric preview, exploded schematic, and diagnostic fallback inspection cards (`#12`, `#17`).

## Inspection cards and tessellation study in 0.4.3

- Extended the optional [knob inspection card](docs/inspect-knob.md) (`inspect_knob`, including `--compare`) to compare directly against `out/overlay.svg` on the same STL across valid, small, large, asymmetric, planted depth mismatch, stale-digest, and unobservable negative controls (`3,878` B card vs `725` B schematic; `24.4 ms` median on Windows debug; byte-deterministic).
- Added a companion read-only [enclosure inspection card](docs/inspect-enclosure.md) (`inspect_enclosure`) for verified projects such as `fixtures/benchmarks/tier2-desk-console` (`19,213` B SVG; `67.5 ms` median; top/front/section views from STL, verifier clearance findings, SHA-256 bindings, explicit "Physical fit unknown" label, and refusal of stale/failed/mismatched evidence). Human reader evaluation for `#12` remains open and unperformed.
- Completed the independent-shell tessellation study in [docs/benchmarks/clearance.md](docs/benchmarks/clearance.md) across `16`, `32`, and `64` segments in STL and 3MF.

## Archive handling in 0.4.2

The ZIP reader and writer now use zip 9.10.1. The optional slicer supplement reads the archive from disk and accepts a single matching metadata entry up to 4 MiB. Ambiguous names, invalid text or oversized data leave the existing JSON metrics alone. The limit applies to the XML entry, not to the entire archive. Recheck output digests when regenerating bundles across versions because compression implementations can change.

## M0: determine where Makey adds value (Issues #3, #4 — closed)
- **Done (Offline):** Inventoried KiCad CLI/IPC, Seeed KiCad MCP, `circuit-synth`, `atopile`, `CircuitForge`, FreeCAD, OpenSCAD, `build123d`, and Bambu Studio in [docs/tooling-evaluation.md](docs/tooling-evaluation.md) and [ADR-0001](docs/adr/0001-core-stack-and-evidence-contract.md). Selected Rust core + external-tool subprocess boundary (no custom PCB router or B-rep kernel rewrite; rejected BSL-1.1 `CircuitForge`).
- **Done:** Defined canonical `makey.project.json` schema, SHA-256 `EvidenceReport` contract, revision-checked `diff`/`apply`/`undo` ledger, and `ProjectSandbox` confinement.
- **Done:** Configured offline-first Linux CI on GitHub-hosted `ubuntu-latest` ([ci.yml](.github/workflows/ci.yml)) running `cargo fmt`, `clippy`, `test`, negative controls, deterministic ZIP checks, two-tier benchmarks, MCP smoke harness (`scripts/run_agent_bench.py --smoke-test`), and real OpenSCAD/FreeCAD STEP verification (`external-cad-tools`).

## M1: first low-voltage desk prototype, software-only (Issue #2 — closed)
- **Done:** Built complete [baseline-no-pcb](fixtures/fleet-lantern/baseline-no-pcb/) and [custom-carrier](fixtures/fleet-lantern/custom-carrier/) Fleet Lantern fixtures using `ESP32-C6-DevKitC-1 v1.2` with pinned MPNs, datasheet revisions/dates, `.kicad_sch`, `.kicad_pcb`, RS-274X Gerbers, Excellon drill, BOM/CPL CSVs, synced `.scad`/`.py`/`.stl`/`.3mf` enclosures, and simulated firmware states (`idle`, `busy`, `done`, `needs_attention`).
- **Done:** Implemented independent offline parsers/verifiers catching all 4 injected negative controls (`EDA_OPEN_CONNECTION`, `EDA_FOOTPRINT_MISMATCH`, `CAD_PORT_OBSTRUCTED`, `BUNDLE_STALE_EXPORT`) and verified bit-identical deterministic ZIP exports across fresh workspaces (`eaf87c3fe366cf7037fa2a5b9611f24730f145cb199bd8bf1056faa5397d7b51`).
- **Open (Optional / Host-Dependent):** Execute `kicad-cli` ERC/DRC on hosts where KiCad CLI is installed.

## M2: interoperable agent experience & benchmarks (Issues #1, #4 closed in `v0.3.0`; Issue #5 open)
- **Done:** Implemented bounded JSON-RPC stdio MCP server (`makey mcp --project-root <dir>`) with 13 typed tools (`makey_catalog`, `makey_check`, `makey_export`, `makey_apply`, `makey_undo`, etc.), 4 MiB line bounds, and zero shell/purchase/print tools, plus portable [skills/makey/SKILL.md](skills/makey/SKILL.md).
- **Done (`#1` closed in `v0.3.0`):** Implemented measured photo-to-CAD reconstruction & dev-board blind variant swap guard (`makey reconstruct`) with data-driven `boards.json`, `.stl`/`.3mf`/`.obj`/`.step` reference comparison (`RECON_REFERENCE_MESH_DEVIATION`), `fiducial_px`/`fiducial_length_mm` calibration (`RECON_SCALE_CALIBRATION_MISMATCH`), PNG/JPEG header resolution checks, watertight cylindrical `.stl`/`.3mf`, editable `part.scad` + FreeCAD `part.py` (with real `openscad` CSG & `FreeCADCmd` NURBS `part.step` verified in `ubuntu-latest` CI), and optional `meshroom_batch` invocation across 4 fixtures (`desk-knob-valid`, `desk-knob-unobservable`, `esp32c6-valid-devkitc1`, `esp32c6-blind-variant-swap`). Optional physical test-print fit check remains human-gated.
- **Done (`#5` Qualification & Live Local Runs in `v0.4.0`):** Built Tier 2 modular desk console fixture ([tier2-desk-console](fixtures/benchmarks/tier2-desk-console/), `ESP32-S3-DevKitC-1` + SSD1306 OLED + EC11 rotary encoder + 3 LEDs + debug header), Tier 2 template (`makey init --template tier2-desk-console`), requirement-qualified task acceptance grader (`TaskAcceptanceSpec`, `BENCH_TASK_REQUIREMENT_MISMATCH`, anti-cheat & `unknown`-metric tests in [wave8_agentic_bench.rs](crates/makey-cli/tests/wave8_agentic_bench.rs)), zero-dep MCP benchmark runner with optional hybrid TLS ([run_agent_bench.py](scripts/run_agent_bench.py) `--smoke-test` passing `5/5` in CI), [baseline-scorecard.md](docs/benchmarks/baseline-scorecard.md) (`13/13` gates, `$0.00`), and live `$0.00` comparative evaluations across `Qwen4-35B-A3B-UD-IQ4_XS`, `qwen3.8:27b`, and `gemma4:26b` in [comparative-scorecard.md](docs/benchmarks/comparative-scorecard.md) (`2/4` passing across all three models with zero false passes).
- **Done on main (#5)** [Four scripted MCP controls](docs/benchmarks/offline-controls.md) cover both tiers without inference. Tests require the expected three candidate passes and one routing rejection. Task selection and tool permissions are checked before dispatch, and missing usage stays unknown.
- **Open (`#5` — Authorized Frontier Trial):** Explicitly user-authorized frontier harness comparative run (`--allow-remote-api`).

## M3: procurement and local fabrication (Issue #6 — closed in `v0.3.0`)
- **Done (`#6` closed in `v0.3.0`):** Implemented `makey estimate` (dated `2026-12-25` `parts_availability` matrix, shipping-inclusive low/high ranges, MOQ, tax uncertainty, `is_live_quote: false` comparing No-PCB baseline, manual JLCPCB ZIP upload, and manual PCBWay upload), vendor-formatted JLCPCB & PCBWay BOM/CPL CSV generation inside deterministic ZIPs, real `FreeCADCmd` NURBS `enclosure.step` bundling verified in `ubuntu-latest` CI (`external-cad-tools`), and live headless `bambu-studio` CLI `result.json` + `Metadata/slice_info.config` slicing verified on Windows (`77 min`, `SLICER_PRINTABILITY_WARNING`, `print_dispatched: false`) with offline geometric fallback when absent. Optional low-voltage physical bench bring-up remains separately human-gated.

## M4: learn from the experiments
- **Open:** Generalize verified reusable board/peripheral profiles once physical bring-up reports validate tolerances and thermal/RF behavior. Released publicly under the MIT License ([LICENSE](LICENSE)).

## Enclosure verification follow-up

The [held-out wall study](docs/benchmarks/clearance.md) found narrow ribs
between sampled rays. The verifier now clips mesh triangles to the wall
and checks rectangular plug corridors and round button apertures. Tests
cover sloping faces, both depth limits, 32-sided exports, and independently
modeled watertight shells at `16`, `32`, and `64` segments in both STL and
3MF. The documented `32`-gon inradius minus `0.01 mm` inset clears unshifted
`32`- and `64`-segment round shells (narrow `0.010` to `0.024 mm` rim band,
catching `>= 0.015 mm` at 32 segments and `>= 0.030 mm` at 64 segments) and
all tested rectangular wall subdivisions (`16`/`32`/`64`, catching
`>= 0.020 mm`), while flagging coarse `16`-segment inscribed round apertures
unless circumscribed or tessellated to `>= 32` segments.
