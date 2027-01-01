# Architecture

Makey has two parts that share one Rust library and one command:

- **Idea to build** (`makey parts`, `new`, `make`), in `crates/makey-core/src/build/`. See [how a build works](build-flow.md).
- **Project checks**, for KiCad and CAD files made by hand. The rest of this page describes them.

| Build module | Job |
| --- | --- |
| `library` | Parts data, generated from board files |
| `design` | Addresses, pins, power |
| `case`, `fit` | Places parts; separately checks the exported case |
| `firmware` | PlatformIO project and part drivers |
| `carrier` | KiCad schematic and board |
| `guide`, `render` | Build guide and pictures |
| `make`, `toolchain` | Runs the tools and collects results |
| `tools` | The five MCP tools for builds |

## Project checks

`makey check` reads files without needing KiCad, so a pass means their structure is consistent. It is not proof that a board can be made. It warns when KiCad could not open a file, and when a case is a closed box.

## Canonical Local Project
A Makey project is rooted at `--project-root` and anchored by `makey.project.json` containing requirements, `safety_class` (`low_voltage_non_safety_critical`), baseline vs custom `architectures`, datasheet-pinned `parts` (with optional dated distributor/availability metadata), `power_budget`, `net_intent`, parametric `mechanical` specs + tolerance assumptions, simulated `firmware` specs, and artifact paths.

Every command returns a machine-readable `EvidenceReport` (`schema_version: "1.0.0"`) recording:
- `input_hashes`: SHA-256 hex digests of every inspected file
- `tool_versions`: probed host binaries (`kicad-cli`, `freecadcmd`, `openscad`, `bambu-studio`, `meshroom`) via `makey doctor` (probing both `PATH` and standard OS installation directories without installing binaries or opening interactive GUI windows)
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
- **StdIO MCP (`makey mcp`)**: Bounded JSON-RPC 2.0 server (`MAX_MCP_LINE_BYTES = 4 MiB`) exposing 18 typed tools (`makey_*`) and `makey://project/manifest` resource reads strictly inside `ProjectSandbox`. Zero arbitrary shell, purchase, printer dispatch, or outbound network tools exist.
- **Benchmarks (`makey bench` & `scripts/run_agent_bench.py`)**: Deterministic gate runner, requirement-qualified workspace grader (`TaskAcceptanceSpec` / `BENCH_TASK_REQUIREMENT_MISMATCH` verifying board profile, supply rail, required parts/nets/cutouts/buttons/firmware, revision advance, and export identity while reporting unavailable transcript fields as `null`/`unknown` and separating `build_to_bundle_elapsed_ms` from `grading_duration_ms`), and zero-dependency OpenAI-compatible MCP harness with optional hybrid TLS (`--smoke-test` and endpoint tests verified in CI).
- **Portable Agent Skill (`skills/makey/SKILL.md`)**: Model-agnostic instructions enforcing off-the-shelf first evaluation, independent verification gates, and human approval boundaries.

## Verification Engines & External Tool Boundary
- **EDA (`eda.rs`) & Board Catalog (`catalog.rs`):** Bounded S-expression parser (`MAX_SEXPR_DEPTH = 256`) for `.kicad_sch` / `.kicad_pcb` verifying schematic/PCB/BOM parity, footprint alignment (transforming pad-local coordinates by parent `(at fx fy angle)`), layer-aware `F.Cu`/`B.Cu`/via/zone/T-junction copper graphs (`0.05 mm` snap), pinned MPN/datasheet metadata, voltage ratings, power budgets, Liang-Barsky RF antenna copper keepout, board USB-MIDI/dimension capability guards, and zero hidden ERC/DRC exclusions. Parses `kicad-cli` JSON ERC/DRC reports when installed.
- **Mechanical CAD (`cad.rs`) & Photo-to-CAD (`reconstruct.rs`):** Watertight 2-manifold monolithic and split two-piece enclosure generators plus bounded STL/3MF/OBJ parsers (`MAX_3MF_MODEL_BYTES = 64 MiB`) and ISO-10303-21 STEP `CARTESIAN_POINT` bounds extraction verifying positive volume, zero non-manifold edges, outer bounding box, cavity clearance, mounting/button alignment, RF wall keepout, and **all-5-face 3D ray-triangle port & button obstruction checks** (`CAD_PORT_OBSTRUCTED`, `CAD_BUTTON_OBSTRUCTED`). Each listed STL and 3MF gets its own connector and button checks. Obstruction evidence identifies the file. The first mesh supplies summary statistics only. Unsupported connector faces and invalid wall or opening dimensions stop CAD synchronization before files are changed. Syncs sanitized `.scad` and FreeCAD `.py` (`body.exportStep`) scripts alongside `.stl`/`.3mf`, and in `reconstruct` checks `fiducial_px`/`fiducial_length_mm` calibration (`RECON_SCALE_CALIBRATION_MISMATCH`), `.stl`/`.3mf`/`.obj`/`.step` reference deviations, optional `meshroom_batch` runs, and optional `FreeCADCmd` NURBS `part.step`.
- **Fabrication Bundles (`bundle.rs`) & Costing (`estimate.rs`):** Validates RS-274X Gerbers, Excellon drill files, strict BOM (MPN/Qty/Footprint) and numeric CPL CSV parity, and `bundle-manifest.json` staleness (`BUNDLE_STALE_EXPORT`), generating vendor-formatted JLCPCB & PCBWay CSVs and optional `FreeCADCmd` `enclosure.step` solids inside bit-identical deterministic ZIP packages, plus dated `parts_availability` matrices (`makey estimate`).
- **Local Slicing (`slicer.rs`):** Discovers bundled `BBL` machine/process/filament profiles and invokes headless `bambu-studio` CLI (`--load-settings`, `--load-filaments`, `--arrange 1`, `--slice 0`, `--export-3mf`) inside `ScopedTempDir`, parsing `result.json` + `Metadata/slice_info.config` and emitting `SLICER_PRINTABILITY_WARNING` `Info` diagnostics while falling back deterministically when absent (`print_dispatched: false`).
- **External License & Security Boundary:** `kicad-cli` (GPL-3.0+), `openscad` (GPL-2.0), `FreeCADCmd` (LGPL-2.0+), `bambu-studio` (AGPL-3.0), and `meshroom_batch` (MPL-2.0) are never statically linked or redistributed. See [ADR-0001](adr/0001-core-stack-and-evidence-contract.md), [tooling-evaluation.md](tooling-evaluation.md), and [security.md](security.md).

## Safety & External Handoffs
- Low-voltage USB/non-safety-critical prototypes only (`SAFETY_SCOPE_VIOLATION` rejects mains, high-energy batteries, hazardous actuation, or safety-critical classes).
- Cost estimates (`makey estimate`) and local print previews (`makey preview`) run strictly offline with dated ranges (`price_date`, `is_live_quote: false`, `print_dispatched: false`). Manual ZIP upload remains first-class.
