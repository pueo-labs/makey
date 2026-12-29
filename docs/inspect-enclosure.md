# Inspect a verified enclosure locally

This optional read-only source example renders a measured SVG inspection card for a verified Makey enclosure project such as `fixtures/benchmarks/tier2-desk-console`. It reads the passing `check` report, `makey.project.json`, and the enclosure STL (plus 3MF when declared), checks all SHA-256 input digests, and draws three orthographic views at one uniform scale:

1. **01 Top face (XY, `Z = max_z`):** Solid outer top wall triangles and boundary edges extracted directly from the STL, with dashed section line `A-A` and dashed green required-clearance overlays for top cutouts and round button openings.
2. **02 Front face (YZ, `X = min_x`):** Solid front wall triangles and boundary edges extracted directly from the STL, with dashed green required-clearance overlays for front connector cutouts.
3. **03 Section A-A (XZ, `Y = mid_y`):** Plane-triangle intersection segments sliced directly through the STL mesh at the Y midplane, showing wall thickness and through-wall cutouts.

Run from the repository root in a POSIX shell with Rust installed. Use a fresh local folder and a trusted checkout.

```sh
set -eu
study=$(mktemp -d)
cp -r fixtures/benchmarks/tier2-desk-console "$study/console"
cargo run --locked -q --bin makey -- --json --project-root "$study/console" check > "$study/console/report.json"
cargo run --locked -q -p makey-core --example inspect_enclosure -- "$study/console" > "$study/enclosure-card.svg"
cargo run --locked -q -p makey-core --example inspect_enclosure -- --isometric "$study/console" > "$study/enclosure-card-iso.svg"
cargo run --locked -q -p makey-core --example inspect_enclosure -- --json --isometric "$study/console"
printf '%s\n' "$study/enclosure-card.svg" "$study/enclosure-card-iso.svg"
```

## Evidence bounds and refusal controls

The reader needs no external CAD binary or renderer. It accepts only regular files up to 4 MiB each inside the project sandbox and refuses with a nonzero exit when any of the following fail:

- `report.json` is not a passing `check` report (`status == "pass"`, `schema_version == "1.0.0"`, zero error or `CAD_*` diagnostics).
- `report.json` disagrees with `makey.project.json` on `project_id`, `project_revision`, or `mesh_stats`.
- Any SHA-256 digest in `report.input_hashes` disagrees with `makey.project.json`, `enclosure_stl`, or `enclosure_3mf` on disk (stale evidence).
- Either parsed mesh is non-manifold, has non-positive signed volume, or disagrees with `enclosure_outer_mm` beyond `0.5 mm`.

Every rendered card embeds the verified SHA-256 digests, classifies aperture dimensions by source provenance (`Measured` / `Inferred`), lists aperture clearance findings from the report (`USB_C_OTG`, `OLED_WINDOW`, `EC11_SHAFT` on `tier2-desk-console`), and labels the drawing **Physical fit unknown**. A passing wall-clearance check does not certify print tolerances, cable bend radii, assembly clearance, or physical fit.

Optional flags:

- `--isometric`: appends panel `04 Isometric preview` (painter-sorted neutral-shaded projection of the actual verified STL triangles showing top and front faces together) and panel `05 Exploded schematic` (top shell, carrier PCB bounding box with optional RF keepout, and base floor derived strictly from known manifest dimensions, labeled as schematic only with fastener and assembly fit unknown).
- `--show-diagnostics`: allows rendering a failure diagnostic card when `report.json` has `status == "fail"` (for example `fixtures/fleet-lantern/negatives/obstructed-port` or a shifted `OLED_WINDOW` 3MF), while still enforcing every SHA-256 digest, metadata, manifold-mesh, and 4 MiB guard. Failing apertures are marked with both crossed red dashed overlays and `FAIL (<diagnostic_code>)` text under a `VERIFIER FAILED - DO NOT FABRICATE` header.
- `--json`: emits structured JSON card metadata, digests, bounds checks, and per-aperture findings.

## Measured output and tests

Run `cargo test -p makey-core --example inspect_enclosure` (4 tests) and `cargo test -p makey-core --test cad_inspection_cards` (3 tests) to verify:

- `tier2-desk-console` round-trip rendering (both orthographic-only and `--isometric`), byte determinism, SHA-256 bindings, uniform scale across all three orthographic views, and panel containment for orthographic, isometric, and exploded views.
- `fleet-lantern/custom-carrier` round-trip rendering.
- `fleet-lantern/negatives/obstructed-port` and shifted `OLED_WINDOW` diagnostic cards under `--show-diagnostics` (refused by default; stale digests refused in both modes).
- Refusal of stale manifest/STL/3MF digests, failed reports by default, wrong status (`warn`/`blocked`), wrong command, mismatched `project_id`/`project_revision`/`mesh_stats`, and files exceeding 4 MiB.

On one Windows x64 debug build, `fixtures/benchmarks/tier2-desk-console` produced a `19,374`-byte orthographic card (`2.818 px/mm`) and an `81,349`-byte orthographic+isometric+exploded card (`434` visible STL triangles, byte-identical across 5 invocations, `55.2 ms` median including process startup and STL/3MF verification). On `fixtures/fleet-lantern/negatives/obstructed-port`, `--show-diagnostics --isometric` produced a `54,207`-byte diagnostic card flagging `USB_C_UART` (`CAD_PORT_OBSTRUCTED`). Timing varies by machine. No human reader study has been run, and the example remains separate from CLI and MCP outputs.
