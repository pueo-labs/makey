# Architecture

## Canonical Local Project
A Makey project is rooted at `--project-root` and anchored by `makey.project.json` containing requirements, `safety_class` (`low_voltage_non_safety_critical`), baseline vs custom `architectures`, datasheet-pinned `parts`, `power_budget`, `net_intent`, parametric `mechanical` specs + tolerance assumptions, simulated `firmware` specs, and artifact paths.

Every command returns a machine-readable `EvidenceReport` (`schema_version: "1.0.0"`) recording:
- `input_hashes`: SHA-256 hex digests of every inspected file
- `tool_versions`: probed host binaries (`kicad-cli`, `freecadcmd`, `openscad`, `bambu-studio`, `meshroom`) via `makey doctor`
- `status`: `pass | warn | fail | blocked`
- `diagnostics[]`: typed severity, error code, design object, evidence, and remediation
- `assumptions[]` & `coverage_limits[]`: explicit verification boundary (for example, offline structural checks vs full KiCad geometric DRC or physical bench bring-up)
- `artifact_digests`: SHA-256 hex digests of generated outputs

User edits are protected against silent overwrites via a preview/apply/undo ledger:
- `makey diff` previews JSON merge-patch changes without touching disk.
- `makey apply --expected-revision <N>` rejects stale revisions (`REVISION_CONFLICT`) and writes a backup snapshot in `.makey/history/` before incrementing `revision`.
- `makey undo` restores the prior snapshot cleanly.

## Workspace Crates & Surfaces
- **`crates/makey-core`**: Pure-Rust library (`schema`, `sandbox`, `doctor`, `ledger`, `init`, `plan`, `sexpr`, `eda`, `cad`, `bundle`, `estimate`, `slicer`, `check`, `reconstruct`, `mcp`, `bench`).
- **`crates/makey-cli`**: Binary `makey` providing `doctor`, `init`, `inspect`, `plan`, `diff`, `apply`, `undo`, `sync-cad`, `check`, `export`, `estimate`, `preview`, `reconstruct`, `bench`, and `mcp`.
- **StdIO MCP (`makey mcp`)**: JSON-RPC 2.0 server exposing 12 bounded tools (`makey_*`) and `makey://project/manifest` resource reads strictly inside `ProjectSandbox`. Zero arbitrary shell, purchase, printer dispatch, or outbound network tools exist.
- **Portable Agent Skill (`skills/makey/SKILL.md`)**: Model-agnostic instructions enforcing off-the-shelf first evaluation, independent verification gates, and human approval boundaries.

## Verification Engines & External Tool Boundary
- **EDA (`eda.rs`):** Recursive S-expression parser for `.kicad_sch` / `.kicad_pcb` verifying schematic/PCB/BOM parity, footprint alignment, 2D net-graph copper pad connectivity (`0.05 mm` trace-to-pad snap), pinned MPN/datasheet metadata, voltage ratings, power budgets, RF antenna copper keepout, and zero hidden ERC/DRC exclusions. Delegates optionally to `kicad-cli` (GPL-3.0+ external binary) when installed.
- **Mechanical CAD (`cad.rs`):** Rectilinear watertight 2-manifold generator and STL/3MF parser verifying positive volume, zero non-manifold edges, outer bounding box, cavity clearance, mounting/button alignment, RF wall keepout, and **3D ray-triangle port obstruction checks** (`CAD_PORT_OBSTRUCTED`). Syncs editable `.scad` and FreeCAD `.py` scripts alongside `.stl`/`.3mf`.
- **Fabrication Bundles (`bundle.rs`):** Validates RS-274X Gerbers, Excellon drill files, BOM/CPL CSV parity, and `bundle-manifest.json` staleness (`BUNDLE_STALE_EXPORT`), producing bit-identical deterministic ZIP packages (sorted paths, `1980-01-01` timestamps, normalized `project_root = "."` in embedded report).
- **External License Isolation:** `kicad-cli` (GPL-3.0+), `openscad` (GPL-2.0), `FreeCADCmd` (LGPL-2.0+), `bambu-studio` (AGPL-3.0), and `meshroom_batch` (MPL-2.0) are never statically linked or redistributed. See [ADR-0001](adr/0001-core-stack-and-evidence-contract.md) and [tooling-evaluation.md](tooling-evaluation.md).

## Safety & External Handoffs
- Low-voltage USB/non-safety-critical prototypes only (`SAFETY_SCOPE_VIOLATION` rejects mains, high-energy batteries, hazardous actuation, or safety-critical classes).
- Cost estimates (`makey estimate`) and local print previews (`makey preview`) run strictly offline with dated ranges (`price_date`, `is_live_quote: false`, `print_dispatched: false`). Manual ZIP upload remains first-class.
