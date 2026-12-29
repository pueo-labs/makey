# Makey

An idea-to-physical-prototype workbench for makers, engineers, and agentic systems. Sketch an idea, evaluate off-the-shelf alternatives before building custom hardware, verify electrical/mechanical/fabrication artifacts independently, and package a deterministic, vendor-ready bundle at `$0` external cost.

> **Current Status (`v0.5.0`, Public MIT Release):** Hardened offline CLI (`makey`), bounded stdio MCP server (`makey mcp`), portable agent skill (`skills/makey/SKILL.md`), data-driven dev-board catalog (`makey catalog`), keyed partial manifest patches and offline benchmark comparison (`#16`), STL isometric preview, exploded schematic, and diagnostic fallback inspection cards (`#17`), footprint-transform & layer-aware EDA/CAD/bundle verifiers, `.stl`/`.3mf`/`.obj`/`.step` + fiducial-calibrated photo-to-CAD (`part.scad`, `part.py`, `part.step`, optional `meshroom_batch`), headless `bambu-studio` CLI 3MF slicing + `SLICER_PRINTABILITY_WARNING`, dated `parts_availability` estimates, requirement-qualified anti-cheat agentic benchmark grading (`TaskAcceptanceSpec`), zero-dep MCP agent benchmark driver (`scripts/run_agent_bench.py` with hybrid-TLS & comparative runs across `Qwen4-35B-A3B`, `qwen3.8:27b`, and `gemma4:26b` at `$0`), and `ubuntu-latest` CI (including live `openscad` + `freecadcmd` STEP checks) are implemented and verified. Frontier LLM comparative runs (`#5`), KiCad DRC (`kicad-cli` when absent locally), and physical bench bring-up remain gated outside automated CI.

For local read-only visual inspection from a source checkout, try the [optional knob STL inspection card](docs/inspect-knob.md) or the [optional enclosure inspection card](docs/inspect-enclosure.md).

## What makes it useful

- **Meet the maker where they are:** Start with off-the-shelf `ESP32-C6` / `ESP32-S3` / `RP2350` / `XIAO` development boards (`makey catalog`); design a custom carrier PCB or enclosure only when justified ([plan](crates/makey-core/src/plan.rs)).
- **One Evidence Contract across human and agent:** Every CLI invocation (`makey ... --json`) and MCP tool call (`makey mcp`, 13 typed tools) runs the same Rust core and emits a canonical `EvidenceReport` with SHA-256 input digests, tool probes, diagnostics, and explicit `coverage_limits`.
- **Independent Verification & Negative Controls:** Parses native KiCad `.kicad_sch` / `.kicad_pcb` S-expressions (with parent footprint `(at x y [angle])` transforms, layer-aware `F.Cu`/`B.Cu`/via/zone/T-junction copper graphs, and Liang–Barsky RF keepout checks), `.stl`/`.3mf`/`.obj`/`.step` geometry ([wall-clipped connector and button checks](docs/benchmarks/clearance.md) on enclosure STL and 3MF exports), RS-274X Gerbers, Excellon drill files, strict BOM/CPL CSVs, board USB-MIDI/dimension capabilities, and `bundle-manifest.json` freshness — verified against injected faults (`EDA_OPEN_CONNECTION`, `EDA_FOOTPRINT_MISMATCH`, `CAD_PORT_OBSTRUCTED`, `BUNDLE_STALE_EXPORT`, `EDA_RATING_VIOLATION`, `BOARD_CAPABILITY_MISMATCH`).
- **Measured Photo-to-CAD & Board Variant Guard:** Validates multi-view metric scale, optional PNG/JPEG resolution, `fiducial_px`/`fiducial_length_mm` calibration (`RECON_SCALE_CALIBRATION_MISMATCH`), `.stl`/`.3mf`/`.obj`/`.step` reference deviations (`RECON_REFERENCE_MESH_DEVIATION`), and caliper uncertainties; refuses unobservable dimensions instead of hallucinating (`RECON_UNOBSERVABLE_DIMENSION`); emits editable `part.scad` + FreeCAD `part.py` (and NURBS `part.step` when `FreeCADCmd` is installed) + watertight cylindrical `.stl`/`.3mf` + tolerance coupon + SVG overlay; and rejects blind board swaps (`BOARD_VARIANT_MISMATCH`).
- **Vendor-Ready Bundles, Local Slicing & Zero Surprise Actuation:** Offline by default, zero telemetry, zero background uploads, zero accounts, and zero automated ordering or printer dispatch — while packaging deterministic JLCPCB & PCBWay BOM/CPL CSVs, optional `FreeCADCmd` STEP solids inside the bundle ZIP, dated `parts_availability` matrices, and headless `bambu-studio` CLI `result.json` + `Metadata/slice_info.config` slicing when installed.

## Quick Start

```bash
# Run full workspace build, lints, unit, integration, security, and benchmark tests
cargo test --workspace

# Inspect host EDA/CAD/slicer tools and embedded dev-board catalog
cargo run -q -p makey-cli -- doctor --json
cargo run -q -p makey-cli -- catalog --json

# Compare baseline vs custom carrier, verify everything, and export deterministic ZIP
cargo run -q -p makey-cli -- --project-root fixtures/fleet-lantern/custom-carrier plan
cargo run -q -p makey-cli -- --project-root fixtures/fleet-lantern/custom-carrier check
cargo run -q -p makey-cli -- --project-root fixtures/fleet-lantern/custom-carrier estimate --quantity 5
cargo run -q -p makey-cli -- --project-root fixtures/fleet-lantern/custom-carrier preview

# Run the frozen offline benchmark suite (13/13 gates) and zero-dep MCP smoke harness (5/5 gates)
cargo build --workspace
cargo run -q -p makey-cli -- --project-root . bench
python3 scripts/run_agent_bench.py --smoke-test --makey-bin target/debug/makey --repo-root .

# Check all four task outcomes without a model service
python3 scripts/run_agent_bench.py --offline-controls --makey-bin target/debug/makey --repo-root .

# Launch the bounded stdio MCP server scoped strictly to a project directory
cargo run -q -p makey-cli -- --project-root fixtures/fleet-lantern/custom-carrier mcp
```

The [offline controls](docs/benchmarks/offline-controls.md) expect three passing candidates and one rejected open connection. The runner reports control outcomes separately from candidate passes.

## Documentation & Key Artifacts

- [License (MIT)](LICENSE) — Permissive MIT license with strict external-process isolation for GPL/LGPL/AGPL tools
- [Roadmap](ROADMAP.md) — Milestone progress (M0–M4) and issue alignment (`#1`, `#2`, `#3`, `#4`, `#6` closed; `#5` open for live LLM benchmarks)
- [Architecture](docs/architecture.md) — Project manifest, CLI/MCP surfaces, sandbox, and evidence contract
- [Security & Threat Model](docs/security.md) — Sandbox confinement, bounded parsers, DoS/injection defenses, and license isolation
- [Tooling Evaluation (Issue #3)](docs/tooling-evaluation.md) — Comparison of KiCad CLI/IPC, Seeed KiCad MCP, `circuit-synth`, `atopile`, `CircuitForge`, FreeCAD, OpenSCAD, `build123d`, and Bambu Studio
- [ADR-0001](docs/adr/0001-core-stack-and-evidence-contract.md) — Core Rust workspace, revision ledger, and GPL/AGPL boundary
- [Baseline Scorecard](docs/benchmarks/baseline-scorecard.md) & [Comparative Scorecard (Issue #5)](docs/benchmarks/comparative-scorecard.md)
- [Research Notes](docs/research.md) & [Experiment Backlog](docs/experiments.md)
- [Portable Agent Skill](skills/makey/SKILL.md) — Model-agnostic agent instructions for Codex, Claude, and local harnesses

## Optional hybrid TLS for model benchmarks

With Python 3.15 and a compatible OpenSSL build, pass `--require-hybrid-tls` to
`scripts/run_agent_bench.py` with an HTTPS endpoint. Remote destinations still
require `--allow-remote-api` and separate authorization. Each request checks a
fresh, certificate-verified TLS 1.3 connection for a group defined in
[RFC 10024](https://www.rfc-editor.org/rfc/rfc10024.html) before sending HTTP
headers or task content. Unsupported runtimes and classical-only peers fail
closed. There is no automatic compatibility retry. Omitting this flag allows
the standard TLS defaults for HTTPS and local HTTP for loopback benchmarks.

This verifies key agreement up to the TLS terminator. It does not establish
post-quantum certificate authentication, origin forwarding protection, model
privacy or protection of stored records. The smoke test is entirely offline.
