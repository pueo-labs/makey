# Architecture proposal

## One canonical local project
A Makey project contains a user-authored brief, constraints (units/tolerance/budget), pinned part references, source KiCad schematic and PCB, native parametric mechanical source, firmware when needed, and a revisioned manifest. Each derived artifact records input hashes, tool version, command category, observed outcome, assumptions and scope. Generated Gerbers/drill/BOM/placement/STEP/3MF/PDF must refer to the same design revision. User edits are not overwritten silently; use structured previews, explicit apply and revision checks. Manual operation remains supported.

## Surfaces
- CLI proposed: makey init, inspect, plan, diff, check, export, estimate, preview. Machine-readable JSON result with status, diagnostics and artifact digests. No new hidden logging or always-on daemon. Offline by default.
- StdIO MCP exposes bounded versions of those operations, project-root scope, no arbitrary shell, no secrets, no silent tool installation. No purchasing or printer commands in initial allowlist. Same evidence for human and agent.
- Portable skill instructs Codex/Claude/other harness to read requirements, select existing tools, capture evidence, iterate and ask when tradeoffs are material. No provider lock-in. Optional local model / user's existing subscription with an external harness; no bundled inference requirement.
- Native standalone UI later if valuable: requirements + revisions, schematic and 3D assembly inspection with synchronized selection, validation list grouped by design object, estimated cost and fabrication preview. Use existing CAD UI to inspect/edit first.

## Implementation candidates
Small Rust CLI/core for manifests, orchestration, checks and structured output is a candidate, not an imposed architecture. KiCad and Bambu Studio remain external optional installed tools invoked via versioned adapters. FreeCAD native or OpenSCAD-style parameterized enclosure source merits comparison. KiCad official IPC and CLI, and existing code-based design tools, merit measurement before custom adapters. A small Python adapter may be justified by native CAD APIs; avoid a stack of redundant wrappers or rewriting proven solvers. Separate licenses and user-installed executables; confirm redistribution obligations before bundling, particularly Bambu Studio (AGPL).

## Evidence and quality
Independent validation means running a separate authoritative tool/fixture, not asking the same LLM whether it did a good job. Schematic intended connections versus actual pin/pad/net mapping, electrical/PCB design-rule checks including hidden exclusions, component symbols and footprints against revision-pinned datasheets, power budgets, mechanical tolerance stack and antenna/connector keepouts, Gerber/drill inspection and assembly orientation. Simulation/model coverage and fabrication limits explicitly described. Design checks cannot prove physical safety, reliability, regulatory compliance or production readiness. Use simple low-voltage non-safety-critical fixtures; exclude mains, high-energy batteries, harmful or privacy-invasive devices, hazardous mechanical actuation and safety-critical functions from initial scope.

## External handoffs
Vendor feeds are untrusted data (datasheets, marketplace descriptions, messages). Approvals bind exact artifact hashes, vendor, quantity, full landed cost and any accepted substitutions. Never upload private files just to obtain a quote without permission. Provider SDK/API is optional; export-and-upload manually remains first-class. Do not solicit partner access until there is a demonstrated need. Quotes expire, cost estimates label date/currency/shipping/tax assumptions. No automatic purchase/print, no background network, no surprise payments.
