# ADR-0001: Core Stack, Evidence Contract, Revision Ledger & External Tool Boundary

- **Status:** Accepted (`2026-12-24`)
- **Context:** Makey requires deterministic verification, strict project-root sandboxing for agentic/MCP callers, identical evidence semantics across CLI and MCP, zero hidden network calls, and clear licensing separation from GPL/AGPL external engineering tools.

## Decision

### 1. Workspace Structure (Rust Core + Binary CLI)
Makey is structured as a Cargo workspace with two crates:
- `crates/makey-core`: Pure-Rust library containing the canonical manifest schema, path sandbox, tool probe (`doctor`), revision/undo ledger, KiCad S-expression parser and independent EDA checks, STL/3MF mesh parser and mechanical fit/keepout verifier, Gerber/drill/BOM/CPL/staleness bundle verifier, deterministic ZIP packager, offline quote estimator, slicer preview, photo-to-CAD reconstruction validator, stdio MCP server, and benchmark grader.
- `crates/makey-cli`: Thin CLI binary (`makey`) built with `clap` exposing human-readable and `--json` `EvidenceReport` output, plus `makey mcp --project-root <dir>` for model-agnostic JSON-RPC over stdio.

**Rationale:**
- Fast startup, single binary distribution, strong type guarantees, and zero C-toolchain surprises across Windows, Linux, and macOS self-hosted runners.
- Pure-Rust dependencies (`serde`, `serde_json`, `sha2`, `zip` deflate-only, `thiserror`, `clap`) keep supply-chain surface small and offline builds deterministic.

### 2. Canonical Project & `EvidenceReport` Contract
Every Makey project has a root `makey.project.json` containing:
- `schema_version`, `project_id`, `name`, `revision` (`u64`), `units` (`"mm"`), and `safety_class` (restricted to `low_voltage_non_safety_critical`; mains, high-energy batteries, and hazardous actuation are explicitly rejected by `makey check`).
- `architectures`: explicit comparison of baseline off-the-shelf module options vs custom PCB carriers so `makey plan` and `makey check` verify whether custom hardware is justified.
- `parts`, `power_budget`, `net_intent`, `mechanical`, `firmware`, `artifacts`, and `exports`.

Every command emits an `EvidenceReport` containing:
- `schema_version`, `command`, `project_root`, `project_revision`
- `input_hashes`: SHA-256 hex digests of every inspected source file
- `tool_versions`: probed external tool statuses (`installed` + exact version or `not_installed`)
- `status`: `pass | warn | fail | blocked`
- `diagnostics`: typed items with `severity`, `code`, `design_object`, `message`, `evidence`, `remediation`
- `assumptions` & `coverage_limits`: explicit honesty boundary (for example, `"DRC/structural checks passed offline; physical bench verification and RF/EMC testing not performed"`)
- `artifact_digests`: SHA-256 hex digests of outputs

### 3. Revision Conflict Prevention, Preview/Apply & Undo Ledger
Silent overwrites destroy user CAD/EDA work. State mutations follow:
1. `makey diff` / `makey_diff`: previews proposed JSON merge/patch changes against `makey.project.json` without modifying disk state.
2. `makey apply` / `makey_apply`: requires `expected_revision`; rejects stale revisions with `REVISION_CONFLICT`; snapshots the prior manifest to `.makey/history/rev-XXXX.json` before incrementing `revision` and writing the updated manifest.
3. `makey undo` / `makey_undo`: restores the immediately preceding snapshot cleanly.

### 4. Strict Sandbox & External-Process License Boundary
- **Sandbox:** `ProjectSandbox` canonicalizes `project_root` and verifies that every read or write target (including non-existent output files resolved via deepest existing ancestor) remains inside `project_root`. Escape attempts return `SCOPE_VIOLATION`.
- **MCP Safety:** The stdio MCP surface exposes only bounded domain tools (`makey_doctor`, `makey_inspect`, `makey_plan`, `makey_diff`, `makey_apply`, `makey_undo`, `makey_check`, `makey_export`, `makey_estimate`, `makey_preview`, `makey_reconstruct`). No arbitrary shell, no purchasing/order execution, no printer dispatch, no network upload.
- **License Separation:** External tools (`kicad-cli` GPL-3.0+, `openscad` GPL-2.0, `FreeCADCmd` LGPL-2.0+, `bambu-studio` AGPL-3.0) are never linked or bundled; Makey invokes user-installed binaries via subprocess only when present and explicitly declares reduced verification coverage when absent.

## Consequences
- Every CLI check and MCP call runs the exact same Rust core, guaranteeing bit-for-bit parity on diagnostics and deterministic bundle ZIP digests.
- Offline CI runs on GitHub-hosted `ubuntu-latest` with zero paid APIs, MIT-clean separation from GPL/AGPL external CAD/slicer binaries, and zero hardware side effects.
