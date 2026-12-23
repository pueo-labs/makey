# Makey

An idea-to-physical-prototype workbench for makers, engineers and agentic systems. Sketch an idea, investigate alternatives, design with existing engineering tools, verify the results and produce an inspectable, fabrication-ready bundle. Build at home or choose a fabrication service. Private research project; nothing is implemented or qualified yet.

## What makes it useful

- Meet the maker where they are: use an off-the-shelf Raspberry Pi or ESP32-C6 development board/module; design a carrier, add-on or enclosure only when needed. Avoid custom hardware when an existing part solves the problem.
- Treat electrical design, mechanical fit, firmware, sourcing, manufacturability and bench testing as one lifecycle, with versioned evidence instead of model claims.
- Use Makey directly via CLI, through an optional MCP server and portable agent skill (Codex/Claude/etc.), or as a standalone application with optional local or explicitly selected hosted model/harness. No inference required for deterministic checks or exports.
- Local-first, no telemetry, no background upload, no mandatory account, no model downloads or paid fallback. Fabrication quote estimates offline; network lookups and external file submission explicit, optional and scoped. No order or printer actuation without separate approval.

## Initial experiment

Design a small USB-powered desk status light with a readily available development module, a simple custom carrier only if justified, and printable enclosure. Compare a no-PCB version with a custom-board version. Produce editable schematic/PCB/CAD, exact component BOM, firmware and build notes, independent electrical/mechanical checks, and manufacturing bundle with delivered-cost range. No purchase or printer activation required. Physical bench verification is a subsequent milestone, not implied by DRC passing.

See [roadmap](ROADMAP.md), [architecture](docs/architecture.md), [research notes](docs/research.md), and [experiment backlog](docs/experiments.md).

## Photos and measured objects
Another entry point is a photo or set of photos with a physical scale reference. Reconstruct visible geometry as a reference, capture critical dimensions manually, then make an editable parametric part or design around the object. No one-photo accuracy promise. Compare a simple non-structural replacement knob against held-out caliper dimensions and mating geometry. See [experiment and validation issue #1](https://github.com/pueo-labs/makey/issues/1).
