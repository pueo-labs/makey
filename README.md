# Makey

An idea-to-physical-prototype workbench for makers, engineers, and agentic systems. Sketch an idea, evaluate off-the-shelf alternatives before building custom hardware, verify electrical/mechanical/fabrication artifacts independently, and package a deterministic, vendor-ready bundle at `$0` external cost.

> **Current Status:** Offline CLI (`makey`), bounded stdio MCP server (`makey mcp`), portable agent skill (`skills/makey/SKILL.md`), independent EDA/CAD/bundle verifiers, measured photo-to-CAD reconstruction, and two-tier offline benchmarks are implemented and verified in software. Physical bench testing, RF/EMC measurements, and external GUI CAD/slicer execution (when `kicad-cli`, `FreeCADCmd`, `openscad`, or `bambu-studio` are not installed) remain explicitly outside automated offline coverage.

## What makes it useful

- **Meet the maker where they are:** Start with off-the-shelf ESP32-C6 / ESP32-S3 development boards; design a custom carrier PCB or enclosure only when justified ([plan](crates/makey-core/src/plan.rs)).
- **One Evidence Contract across human and agent:** Every CLI invocation (`makey ... --json`) and MCP tool call (`makey mcp`) runs the same Rust core and emits a canonical `EvidenceReport` with SHA-256 input digests, tool probes, diagnostics, and explicit `coverage_limits`.
- **Independent Verification & Negative Controls:** Parses native KiCad `.kicad_sch` / `.kicad_pcb` S-expressions, STL/3MF meshes, RS-274X Gerbers, Excellon drill files, BOM/CPL CSVs, and `bundle-manifest.json` freshness — verified against injected faults (`EDA_OPEN_CONNECTION`, `EDA_FOOTPRINT_MISMATCH`, `CAD_PORT_OBSTRUCTED`, `BUNDLE_STALE_EXPORT`, `EDA_RATING_VIOLATION`).
- **Measured Photo-to-CAD & Board Variant Guard:** Validates multi-view metric scale and caliper uncertainties, refuses unobservable dimensions instead of hallucinating (`RECON_UNOBSERVABLE_DIMENSION`), emits editable `.scad` + watertight `.stl`/`.3mf` + tolerance coupon + SVG overlay, and rejects blind board swaps such as `ESP32-C6-DevKitM-1` (`48.26 mm`) vs `ESP32-C6-DevKitC-1 v1.2` (`51.80 mm`) (`BOARD_VARIANT_MISMATCH`).
- **Local-First & Zero Surprise Actuation:** Offline by default, zero telemetry, zero background uploads, zero mandatory accounts, and zero automated ordering or printer dispatch.

## Quick Start

```bash
# Run full workspace build, lints, and 13 unit/integration/benchmark tests
cargo test --workspace

# Inspect host EDA/CAD/slicer tool availability honestly (never auto-installs)
cargo run -q -p makey-cli -- doctor --json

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
- [Tooling Evaluation (Issue #3)](docs/tooling-evaluation.md) — Comparison of KiCad CLI/IPC, Seeed KiCad MCP, `circuit-synth`, `atopile`, `CircuitForge`, FreeCAD, OpenSCAD, `build123d`, and Bambu Studio
- [ADR-0001](docs/adr/0001-core-stack-and-evidence-contract.md) — Core Rust workspace, revision ledger, and GPL/AGPL boundary
- [Baseline Benchmark Scorecard (Issue #5)](docs/benchmarks/baseline-scorecard.md) — Frozen Tier 1 + Tier 2 + Photo-to-CAD results (`13/13` gates, `$0.00`)
- [Research Notes](docs/research.md) & [Experiment Backlog](docs/experiments.md)
- [Portable Agent Skill](skills/makey/SKILL.md) — Model-agnostic agent instructions for Codex, Claude, and local harnesses
