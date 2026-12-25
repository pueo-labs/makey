# Makey Evidence Contract & Diagnostic Reference

All CLI commands (`makey ... --json`) and stdio MCP tool calls (`makey mcp --project-root <dir>`) invoke the identical `makey-core` engine and emit one canonical `EvidenceReport` JSON structure:

- `schema_version`: `"1.0.0"`
- `command`: operation identifier
- `project_root` & `project_revision`
- `input_hashes`: SHA-256 hex digests of inspected inputs
- `tool_versions`: detected external binaries (`kicad-cli`, `freecadcmd`, `openscad`, `bambu-studio`, `meshroom`)
- `status`: `pass | warn | fail | blocked`
- `diagnostics[]`: `{ severity, code, design_object, message, evidence, remediation }`
- `assumptions[]` & `coverage_limits[]`: explicit honesty boundaries
- `artifact_digests`: SHA-256 hex digests of generated outputs

## Key Error & Diagnostic Codes

| Code | Domain | Meaning |
| :--- | :--- | :--- |
| `SCOPE_VIOLATION` | Sandbox | Path escapes `--project-root` |
| `REVISION_CONFLICT` | Ledger | `expected_revision` mismatch during `apply` |
| `SAFETY_SCOPE_VIOLATION` | Safety | Non-low-voltage or safety-critical scope rejected |
| `EDA_OPEN_CONNECTION` | EDA | Unrouted copper pad or missing net endpoint |
| `EDA_FOOTPRINT_MISMATCH` | EDA | BOM / schematic / PCB footprint disagreement |
| `EDA_SCH_PCB_PARITY` | EDA | Component missing from schematic or PCB |
| `EDA_HIDDEN_EXCLUSION` | EDA | Hidden ERC/DRC exclusions present |
| `EDA_RATING_VIOLATION` | EDA | Component voltage rating below supply voltage |
| `EDA_POWER_BUDGET_EXCEEDED` | EDA | Summed current exceeds supply budget |
| `EDA_ANTENNA_KEEPOUT_COPPER` | EDA | Copper trace enters RF antenna keepout zone |
| `CAD_PORT_OBSTRUCTED` | CAD | Enclosure wall blocks or under-sizes port opening |
| `CAD_NON_MANIFOLD_OR_EMPTY` | CAD | Mesh fails closed 2-manifold or positive-volume check |
| `CAD_ANTENNA_KEEPOUT_VIOLATION` | CAD | Enclosure wall clearance below RF keepout limit |
| `BUNDLE_STALE_EXPORT` | Bundle | Sources modified since `bundle-manifest.json` |
| `RECON_UNOBSERVABLE_DIMENSION` | Photo-CAD | Missing critical dimension; refuses hallucination |
| `BOARD_VARIANT_MISMATCH` | Photo-CAD | Physical board measurement/module contradicts declared profile |
