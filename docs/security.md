# Makey Security & Threat Model

Makey runs untrusted CAD/EDA/JSON/capture artifacts and exposes a local stdio MCP server (`makey mcp`) to AI agents. Its security boundaries are enforced in pure Rust (`makey-core`) with zero background network calls.

## 1. Confinement (`ProjectSandbox`)
- Every CLI and MCP operation is anchored to `--project-root` (`ProjectSandbox::new`).
- `ProjectSandbox::resolve` lexically normalizes paths, rejects `..` escapes, and canonicalizes the deepest existing ancestor (`std::fs::canonicalize`) to defeat symlink traversal (`CWE-22`, `CWE-59`).
- Directory scans (such as `gerber_dir` and `.makey/history` undo snapshots) resolve every discovered entry back through `ProjectSandbox::resolve_existing` before reading, hashing, or deleting.
- `validate_safe_identifier` enforces `[A-Za-z0-9_-]{1,64}` on `project_id` during `diff`, `apply`, and `export` so bundle ZIP paths cannot escape `out_dir`.

## 2. Bounded Parsers & DoS Protection
- **Stdio MCP Server (`mcp.rs`):** Enforces `MAX_MCP_LINE_BYTES = 4 MiB` via a bounded buffered line reader (returning JSON-RPC `-32600` without OOM on oversized lines), `quantity` in `1..=100_000`, and finite `layer_height_mm` in `0.04..=1.0`.
- **KiCad S-Expressions (`sexpr.rs`):** Bounds document input size (`MAX_SEXPR_BYTES = 32 MiB`) and parenthesis recursion depth (`MAX_SEXPR_DEPTH = 256`) to prevent stack overflow and memory exhaustion.
- **3MF & STL Meshes (`cad.rs`):** Protects against ZIP bombs by verifying uncompressed entry sizes (`MAX_3MF_MODEL_BYTES = 64 MiB`) and reading via `Read::take(MAX_3MF_MODEL_BYTES + 1)`. Binary/ASCII STL and 3MF mesh counts are capped (`MAX_MESH_TRIANGLES = 2,000,000`) with checked arithmetic.
- **Numeric Bounds (`eda.rs`, `cad.rs`):** Rejects `NaN`, `±Inf`, negative costs/currents/margins, and non-positive voltages/dimensions (`EDA_INVALID_NUMERIC_BOUND`, `CAD_INVALID_DIMENSION`).

## 3. Injection & Output Sanitization
- Generated FreeCAD Python scripts (`enclosure.py`), OpenSCAD sources (`enclosure.scad`), ASCII STLs (`solid <name>`), OPC 3MF metadata XML, and SVG overlays (`overlay.svg`) pass all user-supplied names through `sanitize_comment_text` and `xml_escape`, preventing Python docstring breakouts and XML/SVG markup injection.
- Vendor BOM/CPL CSV generators apply RFC-4180 quoting (`csv_cell`).

## 4. Safe Temporary Files & External Tool Isolation
- All temporary scratch directories (`kicad-cli`, `FreeCADCmd`, `bambu-studio`, and `makey bench`) are created atomically via `ScopedTempDir` (`std::fs::create_dir` with PID + nanosecond + atomic counter) and cleaned up automatically on `Drop`.
- Optional copyleft binaries (`kicad-cli` GPL-3.0+, `openscad` GPL-2.0, `FreeCADCmd` LGPL-2.0+, `bambu-studio` AGPL-3.0) are executed only as standalone subprocesses when explicitly installed on `PATH`, never linked or redistributed.
- Zero arbitrary shell execution, zero background uploads, zero vendor account creation, and zero automated purchasing or printer dispatch (`is_live_quote: false`, `print_dispatched: false`).

## 5. `makey make`
- `makey.build.json` is size-limited, and unknown fields are refused. Names and the idea text are filtered before they reach C++, KiCad or HTML files; tests cover attempts to break out.
- Makey deletes only a `build/` folder that it marked as its own. It refuses links in place of `build/`, `firmware/` or the build file.
- Tools run directly, never through a shell, and have time limits. Makey does not download anything itself.
- **The first firmware build uses the network.** PlatformIO downloads the ESP32 compiler and the pinned driver libraries. Nothing about the project is sent.
- **`app.cpp` is code you are trusting.** It is compiled on your computer and run in an emulator, and a compiler can read any file you can. Read code from strangers before building it, and delete any `firmware/.pio` folder that came with it: libraries there can run scripts. Makey refuses `firmware/lib`, `firmware/boards` and `firmware/variants` for the same reason.
- **`app.py` on a Raspberry Pi project runs on your computer too**, limited to its own folder and without network, where Linux supports that. The report says if it could not be limited. `install.sh` is for the Pi; Makey never runs it.
- KiCad and PrusaSlicer run in containers with no network that see only the folder they work in. The CAD script, compiler, router and emulator run as your user.
- `scripts/setup-tools.sh` needs no root. It checks SHA-256 for the emulator, its library and the router. Python packages are pinned by version, and container images by tag, not by digest.
