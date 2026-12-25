# Makey

An idea-to-physical-prototype workbench for makers, engineers, and agentic systems. Sketch an idea, evaluate off-the-shelf alternatives before building custom hardware, verify electrical/mechanical/fabrication artifacts independently, and package a deterministic, vendor-ready bundle at `$0` external cost.

> **Current Status (`v0.2.0`):** Hardened offline CLI (`makey`), bounded stdio MCP server (`makey mcp`), portable agent skill (`skills/makey/SKILL.md`), data-driven dev-board catalog (`makey catalog`), footprint-transform & layer-aware EDA/CAD/bundle verifiers, cylindrical photo-to-CAD + reference-mesh comparison, external CLI adapters (`kicad-cli`, `FreeCADCmd`, `bambu-studio` when installed), and interactive agentic benchmark grading are implemented and verified in software. Physical bench testing, RF/EMC measurements, and live host external-tool/model runs remain outside automated offline CI coverage.

## What makes it useful

- **Meet the maker where they are:** Start with off-the-shelf `ESP32-C6` / `ESP32-S3` / `RP2350` / `XIAO` development boards (`makey catalog`); design a custom carrier PCB or enclosure only when justified ([plan](crates/makey-core/src/plan.rs)).
- **One Evidence Contract across human and agent:** Every CLI invocation (`makey ... --json`) and MCP tool call (`makey mcp`, 13 typed tools) runs the same Rust core and emits a canonical `EvidenceReport` with SHA-256 input digests, tool probes, diagnostics, and explicit `coverage_limits`.
- **Independent Verification & Negative Controls:** Parses native KiCad `.kicad_sch` / `.kicad_pcb` S-expressions (with parent footprint `(at x y [angle])` transforms, layer-aware `F.Cu`/`B.Cu`/via/zone/T-junction copper graphs, and Liang–Barsky RF keepout checks), STL/3MF meshes (all-5-face 3D ray-casting + button clearance), RS-274X Gerbers, Excellon drill files, strict BOM/CPL CSVs, board USB-MIDI/dimension capabilities, and `bundle-manifest.json` freshness — verified against injected faults (`EDA_OPEN_CONNECTION`, `EDA_FOOTPRINT_MISMATCH`, `CAD_PORT_OBSTRUCTED`, `BUNDLE_STALE_EXPORT`, `EDA_RATING_VIOLATION`, `BOARD_CAPABILITY_MISMATCH`).
- **Measured Photo-to-CAD & Board Variant Guard:** Validates multi-view metric scale, optional local PNG/JPEG resolution, reference-mesh bounding deviations (`RECON_REFERENCE_MESH_DEVIATION`), and caliper uncertainties; refuses unobservable dimensions instead of hallucinating (`RECON_UNOBSERVABLE_DIMENSION`); emits editable `.scad` + watertight cylindrical `.stl`/`.3mf` + tolerance coupon + SVG overlay; and rejects blind board swaps (`BOARD_VARIANT_MISMATCH`).
- **Vendor-Ready Bundles, Local Slicing & Zero Surprise Actuation:** Offline by default, zero telemetry, zero background uploads, zero accounts, and zero automated ordering or printer dispatch — while packaging deterministic JLCPCB & PCBWay BOM/CPL profiles and optional `FreeCADCmd` STEP / `bambu-studio` CLI slice parsing when installed.

## Quick Start

```bash
# Run full workspace build, lints, and 32 unit/integration/security/benchmark tests
cargo test --workspace

# Inspect host EDA/CAD/slicer tools and embedded dev-board catalog
cargo run -q -p makey-cli -- doctor --json
cargo run -q -p makey-cli -- catalog --json

# Compare baseline vs custom carrier, verify everything, and export deterministic ZIP
cargo run -q -p makey-cli -- --project-root fixtures/fleet-lantern/custom-carrier plan
cargo run -q -p makey-cli -- --project-root fixtures/fleet-lantern/custom-carrier check
cargo run -q -p makey-cli -- --project-root fixtures/fleet-lantern/custom-carrier estimate --quantity 5
cargo run -q -p makey-cli -- --project-root fixtures/fleet-lantern/custom-carrier preview

# Run the frozen two-tier offline benchmark suite (13/13 gates at $0.00)
cargo run -q -p makey-cli -- --project-root . bench

# Launch the bounded stdio MCP server scoped strictly to a project directory
cargo run -q -p makey-cli -- --project-root fixtures/fleet-lantern/custom-carrier mcp
```

## Documentation & Key Artifacts

- [Roadmap](ROADMAP.md) — Milestone progress (M0–M4) and issue alignment (`#2`, `#3`, `#4` closed; `#1`, `#5`, `#6` open)
- [Architecture](docs/architecture.md) — Project manifest, CLI/MCP surfaces, sandbox, and evidence contract
- [Security & Threat Model](docs/security.md) — Sandbox confinement, bounded parsers, DoS/injection defenses, and license isolation
- [Tooling Evaluation (Issue #3)](docs/tooling-evaluation.md) — Comparison of KiCad CLI/IPC, Seeed KiCad MCP, `circuit-synth`, `atopile`, `CircuitForge`, FreeCAD, OpenSCAD, `build123d`, and Bambu Studio
- [ADR-0001](docs/adr/0001-core-stack-and-evidence-contract.md) — Core Rust workspace, revision ledger, and GPL/AGPL boundary
- [Baseline Benchmark Scorecard (Issue #5)](docs/benchmarks/baseline-scorecard.md) — Frozen Tier 1 + Tier 2 + Photo-to-CAD results (`13/13` gates, `$0.00`)
- [Research Notes](docs/research.md) & [Experiment Backlog](docs/experiments.md)
- [Portable Agent Skill](skills/makey/SKILL.md) — Model-agnostic agent instructions for Codex, Claude, and local harnesses
