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
printf '%s\n' "$study/enclosure-card.svg"
```

## Evidence bounds and refusal controls

The reader needs no external CAD binary or renderer. It accepts only regular files up to 4 MiB each inside the project sandbox and refuses with a nonzero exit when any of the following fail:

- `report.json` is not a passing `check` report (`status == "pass"`, `schema_version == "1.0.0"`, zero error or `CAD_*` diagnostics).
- `report.json` disagrees with `makey.project.json` on `project_id`, `project_revision`, or `mesh_stats`.
- Any SHA-256 digest in `report.input_hashes` disagrees with `makey.project.json`, `enclosure_stl`, or `enclosure_3mf` on disk (stale evidence).
- Either parsed mesh is non-manifold, has non-positive signed volume, or disagrees with `enclosure_outer_mm` beyond `0.5 mm`.

Every rendered card embeds the verified SHA-256 digests, lists aperture clearance findings from the passing report (`USB_C_OTG`, `OLED_WINDOW`, `EC11_SHAFT` on `tier2-desk-console`), and labels the drawing **Physical fit unknown**. A passing wall-clearance check does not certify print tolerances, cable bend radii, assembly clearance, or physical fit.

## Measured output and tests

Run `cargo test -p makey-core --example inspect_enclosure` (3 tests) to verify:

- `tier2-desk-console` round-trip rendering, byte determinism, SHA-256 bindings, uniform scale across all three orthographic views, and panel viewport containment.
- `fleet-lantern/custom-carrier` round-trip rendering.
- Refusal of stale manifest/STL/3MF digests, failed reports from shifted obstructed openings, wrong status (`warn`/`blocked`), wrong command, mismatched `project_id`/`project_revision`/`mesh_stats`, and files exceeding 4 MiB.

On one Windows x64 debug build, `fixtures/benchmarks/tier2-desk-console` produced a `19,213`-byte SVG card (including trailing newline) with byte-identical output across 10 invocations and a median runtime of `67.5 ms` including process startup and STL/3MF verification. Timing varies by machine. No human reader study has been run, and the example remains separate from CLI and MCP outputs.
