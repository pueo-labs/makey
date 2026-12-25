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
- **`crates/makey-core`**: Pure-Rust library (`schema`, `temp`, `sandbox`, `doctor`, `catalog`, `ledger`, `init`, `plan`, `sexpr`, `eda`, `cad`, `bundle`, `estimate`, `slicer`, `check`, `reconstruct`, `mcp`, `bench`).
- **`crates/makey-cli`**: Binary `makey` providing `doctor`, `catalog`, `init`, `inspect`, `plan`, `diff`, `apply`, `undo`, `sync-cad`, `check`, `export`, `estimate`, `preview`, `reconstruct`, `bench`, and `mcp`.
- **StdIO MCP (`makey mcp`)**: Bounded JSON-RPC 2.0 server (`MAX_MCP_LINE_BYTES = 4 MiB`) exposing 13 typed tools (`makey_*`) and `makey://project/manifest` resource reads strictly inside `ProjectSandbox`. Zero arbitrary shell, purchase, printer dispatch, or outbound network tools exist.
- **Portable Agent Skill (`skills/makey/SKILL.md`)**: Model-agnostic instructions enforcing off-the-shelf first evaluation, independent verification gates, and human approval boundaries.

## Verification Engines & External Tool Boundary
- **EDA (`eda.rs`) & Board Catalog (`catalog.rs`):** Bounded S-expression parser (`MAX_SEXPR_DEPTH = 256`) for `.kicad_sch` / `.kicad_pcb` verifying schematic/PCB/BOM parity, footprint alignment (transforming pad-local coordinates by parent `(at fx fy angle)`), layer-aware `F.Cu`/`B.Cu`/via/zone/T-junction copper graphs (`0.05 mm` snap), pinned MPN/datasheet metadata, voltage ratings, power budgets, Liang–Barsky RF antenna copper keepout, board USB-MIDI/dimension capability guards, and zero hidden ERC/DRC exclusions. Parses `kicad-cli` JSON ERC/DRC reports when installed.
- **Mechanical CAD (`cad.rs`):** Watertight 2-manifold monolithic and split two-piece enclosure generators plus bounded STL/3MF parsers (`MAX_3MF_MODEL_BYTES = 64 MiB`) verifying positive volume, zero non-manifold edges, outer bounding box, cavity clearance, mounting/button alignment, RF wall keepout, and **all-5-face 3D ray-triangle port & button obstruction checks** (`CAD_PORT_OBSTRUCTED`, `CAD_BUTTON_OBSTRUCTED`). Syncs sanitized `.scad` and FreeCAD `.py` scripts alongside `.stl`/`.3mf`.
- **Fabrication Bundles (`bundle.rs`):** Validates RS-274X Gerbers, Excellon drill files, strict BOM (MPN/Qty/Footprint) and numeric CPL CSV parity, and `bundle-manifest.json` staleness (`BUNDLE_STALE_EXPORT`), generating vendor-formatted JLCPCB & PCBWay CSVs and optional `FreeCADCmd` STEP models inside bit-identical deterministic ZIP packages.
- **Local Slicing (`slicer.rs`):** Invokes headless `bambu-studio` CLI (`--slice 0 --export-3mf`) inside `ScopedTempDir` to extract `Metadata/slice_info.config` metrics when installed, falling back deterministically when absent (`print_dispatched: false`).
- **External License & Security Boundary:** `kicad-cli` (GPL-3.0+), `openscad` (GPL-2.0), `FreeCADCmd` (LGPL-2.0+), `bambu-studio` (AGPL-3.0), and `meshroom_batch` (MPL-2.0) are never statically linked or redistributed. See [ADR-0001](adr/0001-core-stack-and-evidence-contract.md), [tooling-evaluation.md](tooling-evaluation.md), and [security.md](security.md).

## Safety & External Handoffs
- Low-voltage USB/non-safety-critical prototypes only (`SAFETY_SCOPE_VIOLATION` rejects mains, high-energy batteries, hazardous actuation, or safety-critical classes).
- Cost estimates (`makey estimate`) and local print previews (`makey preview`) run strictly offline with dated ranges (`price_date`, `is_live_quote: false`, `print_dispatched: false`). Manual ZIP upload remains first-class.
