# Roadmap

Status: **Offline workbench core implemented & verified (`$0` software validation); physical bench bring-up, hardware purchases, and live LLM benchmark trials remain gated on explicit authorization.**

## M0: determine where Makey adds value (Issues #3, #4 — closed)
- **Done (Offline):** Inventoried KiCad CLI/IPC, Seeed KiCad MCP, `circuit-synth`, `atopile`, `CircuitForge`, FreeCAD, OpenSCAD, `build123d`, and Bambu Studio in [docs/tooling-evaluation.md](docs/tooling-evaluation.md) and [ADR-0001](docs/adr/0001-core-stack-and-evidence-contract.md). Selected Rust core + external-tool subprocess boundary (no custom PCB router or B-rep kernel rewrite; rejected BSL-1.1 `CircuitForge`).
- **Done:** Defined canonical `makey.project.json` schema, SHA-256 `EvidenceReport` contract, revision-checked `diff`/`apply`/`undo` ledger, and `ProjectSandbox` confinement.
- **Done:** Configured self-hosted private Linux CI on `[self-hosted, pueo-linux]` ([ci.yml](.github/workflows/ci.yml)) running `cargo fmt`, `clippy`, `test`, negative controls, deterministic ZIP checks, and two-tier benchmarks with zero GitHub-hosted minutes.

## M1: first low-voltage desk prototype, software-only (Issue #2 — closed)
- **Done:** Built complete [baseline-no-pcb](fixtures/fleet-lantern/baseline-no-pcb/) and [custom-carrier](fixtures/fleet-lantern/custom-carrier/) Fleet Lantern fixtures using `ESP32-C6-DevKitC-1 v1.2` with pinned MPNs, datasheet revisions/dates, `.kicad_sch`, `.kicad_pcb`, RS-274X Gerbers, Excellon drill, BOM/CPL CSVs, synced `.scad`/`.py`/`.stl`/`.3mf` enclosures, and simulated firmware states (`idle`, `busy`, `done`, `needs_attention`).
- **Done:** Implemented independent offline parsers/verifiers catching all 4 injected negative controls (`EDA_OPEN_CONNECTION`, `EDA_FOOTPRINT_MISMATCH`, `CAD_PORT_OBSTRUCTED`, `BUNDLE_STALE_EXPORT`) and verified bit-identical deterministic ZIP exports across fresh workspaces.
- **Open (Optional / Host-Dependent):** Execute `kicad-cli` ERC/DRC, `FreeCADCmd` STEP export, and `bambu-studio` CLI slicing on hosts where those external binaries are installed.

## M2: interoperable agent experience & benchmarks (Issue #4 closed; Issues #1, #5 open)
- **Done:** Implemented bounded JSON-RPC stdio MCP server (`makey mcp --project-root <dir>`) with 13 typed tools (`makey_catalog`, `makey_check`, `makey_export`, `makey_apply`, `makey_undo`, etc.), 4 MiB line bounds, and zero shell/purchase/print tools, plus portable [skills/makey/SKILL.md](skills/makey/SKILL.md).
- **Done (Offline):** Implemented measured photo-to-CAD reconstruction & dev-board blind variant swap guard (`makey reconstruct`, Issue #1) with data-driven `catalog/boards.json` support, cylindrical watertight `.stl`/`.3mf`, optional PNG/JPEG header validation, reference-mesh bounding deviation checks, and 4 fixtures (`desk-knob-valid`, `desk-knob-unobservable`, `esp32c6-valid-devkitc1`, `esp32c6-blind-variant-swap`).
- **Done (Offline Runner & Baseline):** Built Tier 2 modular desk console fixture ([tier2-desk-console](fixtures/benchmarks/tier2-desk-console/), `ESP32-S3-DevKitC-1` + SSD1306 OLED + EC11 rotary encoder + 3 LEDs + debug header), Tier 2 template (`makey init --template tier2-desk-console`), interactive agentic task grader (`makey bench --list-tasks`, `--grade-task`), MCP repair loop test, and frozen deterministic scorecard ([baseline-scorecard.md](docs/benchmarks/baseline-scorecard.md), `13/13` gates at `$0.00`).
- **Open (Requires Separate Authorization):** Comparative runs of a local Qwen-family checkpoint and an explicitly authorized frontier harness against the frozen benchmark tasks (`#5`), plus real multi-photo scale extraction and physical fit testing (`#1`).

## M3: procurement and local fabrication (Issue #6 — open)
- **Done (Offline & Adapter Ready):** Implemented `makey estimate` (dated shipping-inclusive low/high ranges, MOQ, tax uncertainty, `is_live_quote: false` comparing No-PCB baseline, manual JLCPCB ZIP upload, and manual PCBWay upload), vendor-formatted JLCPCB & PCBWay BOM/CPL CSV generation inside deterministic ZIPs, and `makey preview` with headless `bambu-studio` CLI `Metadata/slice_info.config` parsing + offline mesh-derived fallback (`print_dispatched: false`) and optional `FreeCADCmd` STEP export.
- **Open (Requires Separate Authorization):** Live `bambu-studio` CLI 3MF verification on a host with Bambu Studio installed; optional authorized low-voltage current-limited physical prototype bench test with revision-pinned test report.

## M4: learn from the experiments
- **Open:** Generalize verified reusable board/peripheral profiles once physical bring-up reports validate tolerances and thermal/RF behavior. Keep private until license, secrets, and reproducibility audits complete.
