# Tooling Evaluation & Stack Selection (Issue #3, M0)

Status date: `2026-12-25`

This document evaluates existing EDA, mechanical CAD, and slicer tooling against Makey's core constraints in [README.md](../README.md), [ROADMAP.md](../ROADMAP.md), and [architecture.md](architecture.md):

- Local-first and offline by default (zero hidden telemetry, zero mandatory cloud accounts, zero metered inference fallback)
- Editable native round-trip fidelity (preserve real schematic, PCB, and parametric CAD source files)
- Independent verification (separate authoritative checks rather than LLM self-attestation)
- Clear license and redistribution boundaries (especially GPL/AGPL external binaries)

> **Update, 2027-01-01.** `makey make` now runs these tools on Linux, installed without root by `scripts/setup-tools.sh`:
>
> | Job | Tool | Why |
> | --- | --- | --- |
> | Case | build123d 0.15.0 | Real solids, STEP output, plain Python, installs from PyPI |
> | Firmware | PlatformIO 6.2.0 | One project file pins the compiler and every library |
> | Test run | Espressif QEMU 9.2.2 | The chip maker's own emulator |
> | Slicing | PrusaSlicer | Packaged by Debian, works without a screen |
> | Board | KiCad 10 | Official container; the authority on its own files |
> | Routing | Freerouting 2.6.0 | Works with KiCad's exchange format, so Makey needs no router |
>
> KiCad 10.0.9 was also run on the example boards below. It could not open any of the four files tried.

> **Verification Epistemology:** Upstream specifications documented below reflect vendor/repository documentation inspected during evaluation; locally executed verification is distinguished explicitly from documented capabilities. On the Windows evaluation workstation, `rustc`, `cargo`, `python`, and `bambu-studio.exe` (`C:\Program Files\Bambu Studio\bambu-studio.exe`) are installed and `bambu-studio` CLI slicing was verified live via `makey preview --json`, whereas `kicad-cli`, `FreeCADCmd`, `openscad`, and `meshroom_batch` are absent locally. In public GitHub Actions CI ([ci.yml](../.github/workflows/ci.yml), `ubuntu-latest`), both `openscad` and `freecad` (`freecadcmd`) are installed and executed live in the `external-cad-tools` job. Makey's offline verifiers and `makey doctor` operate consistently across both partial and full-tool hosts.

---

## 1. EDA & Schematic/PCB Automation Comparison

| Tool / Project | Language & Paradigm | License & Redistribution Impact | OS / Arch & Offline Operation | Editable Round-Trip Fidelity | Failure Recovery & Diagnostics | Artifact Quality | Verification Status |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **KiCad CLI (`kicad-cli` 9.x)** | C++ native CLI shipped with KiCad | **GPL-3.0+** (invoke strictly as external user-installed executable; do not statically link) | Windows, macOS, Linux (x64/arm64); 100% offline | Native `.kicad_sch` / `.kicad_pcb` / `.kicad_pro`; lossless | Structured exit codes + JSON ERC/DRC reports (`--exit-code-violations`, JSON output) | Gold-standard Gerbers (RS-274X), Excellon drill, CPL `.pos`, STEP, PDF | Upstream docs verified (`sch erc`, `pcb drc`, `pcb export gerbers/drill/pos/step`); CLI executable **not installed** on evaluation host |
| **Official KiCad IPC (`kicad-python`)** | Python client over KiCad IPC API (protobuf/socket) | **MIT** client talking to GPL-3.0+ running KiCad instance | Requires running KiCad 9+ GUI/session | Direct live manipulation of open KiCad board/project | Strongly typed IPC status errors; avoids fragile legacy SWIG `pcbnew` | Same native KiCad output pipeline | Upstream docs verified; **not executed** locally (requires running KiCad instance) |
| **Seeed Studio KiCad MCP (`Seeed-Studio/kicad-mcp-server`)** | Python MCP server | Metadata notes MIT, though explicit root `LICENSE` file status requires verification before vendoring | Cross-platform Python + KiCad installation | Reads/parses `.kicad_sch` / `.kicad_pcb` and invokes `kicad-cli` | Depends on MCP tool wrappers + `kicad-cli` exit statuses | Delegates manufacturing exports to KiCad | Upstream repo surveyed; **not executed** in local fixture |
| **circuit-synth (`kicad-sch-api` / `mcp-kicad-sch-api`)** | Python + S-expression manipulation + MCP | **MIT** | Cross-platform Python; offline capable | Direct S-expression editing of KiCad schematics/projects | Python exceptions; schematic S-expression validation | Clean KiCad schematics; PCB routing still relies on KiCad | Upstream repo surveyed; **not executed** in local fixture |
| **atopile** | Python + custom declarative `.ato` DSL | **MIT** (dependencies Apache-2.0) | Linux/macOS/Windows via Python + KiCad CLI/libs | One-way/anchored compile from `.ato` -> `.kicad_pcb` (manual PCB edits can require care with layout sync) | Compiler constraint/type solver errors | High-rigor declarative schematics + parameterized components; still relies on KiCad for final fab | Upstream repo surveyed; **not executed** in local fixture |
| **CircuitForge (`rishabhdagli/circuitforge`)** | Python agentic KiCad MCP server | Mixed / **BSL-1.1** in core orchestration modules (restrictive commercial terms) | Python + KiCad | S-expression & file-plane PCB edits | Automated ERC/DRC self-healing loops | End-to-end schematic -> PCB -> fab outputs | Upstream repo surveyed; **rejected as core dependency** due to BSL-1.1 licensing |

### Key EDA Finding
Building another schematic editor, auto-router, or KiCad S-expression fork would duplicate mature tools while risking licensing or round-trip drift. Instead:
1. Keep **KiCad native files** (`.kicad_sch`, `.kicad_pcb`) as canonical editable artifacts.
2. Build a **pure-Rust S-expression parser and independent verifier** in `makey-core` so Makey can verify schematic/PCB parity, footprint alignment, 2D net-graph pad continuity, component ratings, power budgets, and hidden ERC/DRC exclusions **even when `kicad-cli` is absent** (zero-install offline CI & fast sub-second feedback).
3. Wrap **`kicad-cli`** via a clean optional external-process adapter when installed, merging its ERC/DRC JSON diagnostics into the same `EvidenceReport` contract.

---

## 2. Mechanical CAD & Enclosure Comparison

| Tool / Project | Language & Paradigm | License & Redistribution Impact | OS / Arch & Offline Operation | Editable Round-Trip Fidelity | Failure Recovery & Diagnostics | Artifact Quality | Verification Status |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **FreeCAD (`FreeCADCmd`)** | C++ / Python B-rep CAD (`OpenCASCADE`) | **LGPL-2.0+** (commercial-friendly; script/invoke as external tool) | Windows/macOS/Linux; 100% offline headless CLI | `.FCStd` native parametric tree + reproducible `.py` build scripts (warning: topological naming sensitivity if hand-edited carelessly) | Python tracebacks + `Shape.isValid()` / `isClosed()` geometry checks | True NURBS **STEP**, STL, 3MF | Executed live in `ubuntu-latest` CI `external-cad-tools` job (`enclosure.step` in ZIP + reconstructed `part.step`) |
| **OpenSCAD** | Declarative CSG `.scad` language | **GPL-2.0** (invoke strictly as external binary; do not link) | Lightweight CLI on all desktop OSes; 100% offline | Human-readable parametric `.scad` source with clean variables | Fast CLI parse/CSG errors | Watertight STL / 3MF; **no native STEP export** | Executed live in `ubuntu-latest` CI `external-cad-tools` job across Tier 1, Tier 2, and reconstructed `.scad` files |
| **build123d** | Pure-Python B-rep DSL (`OCP` / OpenCASCADE) | **Apache-2.0** | Python environment (`pip`/`uv`); 100% offline | Parametric Python script (`part.py`); editable in code, not a GUI feature tree | Python exceptions + B-rep checks | True **STEP**, STL, 3MF | Upstream docs verified; **not installed** on evaluation host |
| **Makey Built-in Parametric Mesh + Dual-Source Generator** | Rust deterministic generator + STL/3MF parser | **Repo-native** | Zero external deps; sub-millisecond on Win/Linux/macOS | Generates synced `.scad` + FreeCAD `.py` alongside verified watertight `.stl` and `.3mf` | Verifies positive signed volume, closed manifold edges, board cavity fit, port clearance, mounting bosses, RF antenna keepout | Watertight ASCII STL + OPC 3MF directly inspectable in Bambu Studio / PrusaSlicer / FreeCAD | **Locally implemented & verified** in Wave 2 |

### Key Mechanical Finding
No single external CAD package fits every user: makers often inspect `.scad` for simple boxes while mechanical engineers want FreeCAD/STEP. Makey therefore treats **parametric geometry parameters in `makey.project.json`** as canonical, generates synchronized editable `.scad` and FreeCAD `.py` source files plus watertight `.stl` and `.3mf` deliverables natively, validates every mesh independently (manifoldness, bounding box, wall thickness, port obstruction, RF keepout), and delegates optional STEP/native rendering to `FreeCADCmd` or `openscad` when installed.

---

## 3. Local Slicing & Photogrammetry Comparison

| Tool | Role | License | Headless CLI & Offline Behavior | Licensing & Operational Boundary |
| :--- | :--- | :--- | :--- | :--- |
| **Bambu Studio** | Local 3MF slicing preview & print-time/filament estimation | **AGPL-3.0** | `--load-settings`, `--load-filaments`, `--arrange 1`, `--slice 0`, `--outputdir`, `--export-3mf` run offline without cloud login (verified live on Windows with `result.json` + `Metadata/slice_info.config`) | Strict **AGPL-3.0 external process boundary**: never bundle or modify as a hosted network service; user installs locally; Makey falls back to deterministic mesh-volume/layer estimation with explicit `coverage_limits` when absent |
| **AliceVision / Meshroom** | Multi-view photogrammetry reference reconstruction | **MPL-2.0** | `meshroom_batch` runs locally on capable GPU/CPU | Optional external reference mesh producer only; Makey **never** treats raw photogrammetry meshes as manufacturing CAD without metric scale calibration, caliper verification, and explicit uncertainty tracking |

---

## 4. Final Stack Decision

1. **Core Engine (`makey-core`, Rust):** Manifest schema, canonical path sandbox, revision/undo ledger, KiCad S-expression parser & independent EDA verifier, STL/3MF parser & mechanical fit verifier, Gerber/drill/BOM/CPL & stale-export bundle verifier, deterministic ZIP builder, offline quote estimator, local slicer preview, photo-to-CAD reconstruction gate, stdio MCP server, and two-tier benchmark grader.
2. **CLI (`makey-cli`, Rust):** Single static binary exposing `doctor`, `init`, `inspect`, `plan`, `diff`, `apply`, `undo`, `check`, `export`, `estimate`, `preview`, `reconstruct`, `bench`, and `mcp`.
3. **External Optional Adapters:** Version-probed external subprocess invocations (`kicad-cli`, `FreeCADCmd`, `openscad`, `bambu-studio`, `meshroom_batch`) with zero silent installation, zero network telemetry, and explicit `coverage_limits` whenever a binary is absent.
