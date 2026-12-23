# Roadmap

Status: private planning only; not a functioning CAD tool or purchasing service.

## M0: determine where Makey adds value
- Inventory existing PCB and CAD toolchains, official APIs, file formats, license and install/OS constraints. Compare Seeed KiCad MCP, circuit-synth, atopile, CircuitForge with first-party KiCad. Reuse or invoke external tools; do not build a new CAD kernel or routing engine.
- Agree project manifest, artifact hashes, revision and check contract. CLI first; private stdio MCP/skill over identical operations. Inspect locally with no AI or account.
- Validate using exact pinned versions, offline private-runner fixtures, no metered fallback. Check existing runner group and labels before adding CI; no GitHub-hosted or public workloads assumed.

## M1: first low-voltage desk prototype, software-only
- Start with an off-the-shelf development kit, simple LED/button and printable enclosure. Baseline no custom PCB; optional simple carrier candidate. Compare costs and build complexity; preserve native source.
- Capture part identifiers, datasheet source/revision, dimensions, net intent, BOM quantities, planned firmware behavior, test criteria, manufacturer capabilities.
- Independently run schematic/board parity, ERC/DRC, pin-to-pin continuity, footprint and component ratings review, clearance/connector fit, slice preview/material estimate. Negative controls: disconnected pad, wrong footprint, obstructed connector, stale export.
- Rebuild a traceable ZIP of fabrication files, exact revision and evidence from a fresh workspace with zero purchase. Open native CAD files and inspect. DRC clean is not bench-tested or certified.

## M2: interoperable agent experience
- Bounded skill and MCP with useful discovery, typed actions, read/preview/edit/check/export separation, diff/undo, result paths, errors, honest capability status. Standalone CLI can be operated directly or by any local/hosted harness. Optional standalone native UI after CLI proof.
- Compare a small local model (Qwen-family on appropriate local hardware, exact version disclosed), a frontier model through Codex or another existing harness, and a deterministic human-authored control. No paid calls without approval.
- Two difficulty tiers: tiny dev-board status light and a more demanding desk console with display, inputs and custom board/enclosure; independently grade both against requirements, not confidence or aesthetics. Blind review, deliberate errors, tool budget/time/latency and rework counts. No requirement that every model solve every architecture.

## M3: procurement and local fabrication
- Quote estimate with dated shipping-inclusive low/high range, parts availability and minimum order. Vendor adapters optional; manual upload package fully useful without partnership. Distinguish estimates from live quote and order. No sending proprietary CAD, order or accepting substitutions without explicit approval.
- Bambu Studio verified offline slice preview with exact printer/material/settings, 3MF artifact and material/time estimate; no print dispatch. Manual printer handoff first.
- If separately authorized, test one physical prototype with low-voltage current-limited power, inspect fit, verify intended behavior; capture measurements and defects with a revision-specific test report. Don't mark simulated checks as actual measurements.

## M4: learn from the experiments
- Reusable modules with provenance, verified compatibility and known limits; new platform only when prior module cannot satisfy requirements.
- Evaluate wider Raspberry Pi/ESP32 board profiles, mechanical options, additional fabrication services and visual workbench.
- Possible public release only after license, data/secrets and reproducibility review. No public exposure now.