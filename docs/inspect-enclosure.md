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
cargo run --locked -q -p makey-core --example inspect_enclosure -- --markdown --isometric "$study/console" > "$study/enclosure-card.md"
cargo run --locked -q -p makey-core --example inspect_enclosure -- --html --isometric "$study/console" > "$study/enclosure-card.html"
printf '%s\n' "$study/enclosure-card.svg" "$study/enclosure-card-iso.svg" "$study/enclosure-card.md" "$study/enclosure-card.html"
```

## Evidence bounds and refusal controls

The reader needs no external CAD binary or renderer. It accepts only regular files up to 4 MiB each inside the project sandbox and refuses with a nonzero exit when any of the following fail:

- `report.json` is not a passing `check` report (`status == "pass"`, `schema_version == "1.0.0"`, zero error or `CAD_*` diagnostics).
- `report.json` disagrees with `makey.project.json` on `project_id`, `project_revision`, or `mesh_stats`.
- Any SHA-256 digest in `report.input_hashes` disagrees with `makey.project.json`, `enclosure_stl`, or `enclosure_3mf` on disk (stale evidence).
- Either parsed mesh is non-manifold, has non-positive signed volume, or disagrees with `enclosure_outer_mm` beyond `0.5 mm`.

Every rendered card embeds the verified SHA-256 digests, computes bounding box, watertight signed volume (`mm3` / `cm3`), surface area (`mm2`), 6-face STL interior shell wall thickness against `wall_thickness_mm`, `+Z` downward overhang facets exceeding `45 deg`, declared tolerances (`print`, `CNC`, `clearance_margin_mm`), mounting boss alignment offset, and RF keepout target directly from verified artifacts. It classifies aperture dimensions by source provenance (`Measured` / `Inferred`), explicitly marks connector cutouts on non-projected faces (`back_x_max`, `left_y_min`, `right_y_max`) as `[occluded]` / `occluded_not_shown_in_top_front`, marks `Part mass` explicitly `Unknown` (material and infill not bound in CAD artifacts), lists aperture clearance findings from the report (`USB_C_OTG`, `OLED_WINDOW`, `EC11_SHAFT` on `tier2-desk-console`), and labels the drawing **Physical fit unknown**. A passing wall-clearance check does not certify print tolerances, cable bend radii, assembly clearance, or physical fit.

Optional flags:

- `--isometric`: appends panel `04 Isometric preview` (painter-sorted neutral-shaded projection of the actual verified STL triangles showing top and front faces together) and panel `05 Exploded schematic` (top shell, carrier PCB bounding box with optional RF keepout, and base floor derived strictly from known manifest dimensions, labeled as schematic only with fastener and assembly fit unknown).
- `--show-diagnostics`: allows rendering a failure diagnostic card when `report.json` has `status == "fail"` (for example `fixtures/fleet-lantern/negatives/obstructed-port` or a shifted `OLED_WINDOW` 3MF), while still enforcing every SHA-256 digest, metadata, manifold-mesh, and 4 MiB guard. Failing apertures are marked with both crossed red dashed overlays and `FAIL (<diagnostic_code>)` text under a `VERIFIER FAILED - DO NOT FABRICATE` header.
- `--json`: emits structured JSON card metadata, STL geometry/wall/overhang metrics, tolerances, digests, bounds checks, and per-aperture findings.
- `--markdown`: emits a deterministic GitHub-Flavored Markdown companion inspection card with geometry, wall, overhang, tolerance, clearance, and SHA-256 digest tables.
- `--html`: emits a deterministic, self-contained offline HTML5 companion card embedding the verified SVG drawing alongside structured tables, with zero scripts and zero external resource links.

## Measured output and tests

Run `cargo test -p makey-core --example inspect_enclosure` (6 tests) and `cargo test -p makey-core --test cad_inspection_cards` (6 tests) to verify:

- `tier2-desk-console` round-trip rendering (orthographic, `--isometric`, `--json`, `--markdown`, `--html`), byte determinism, SHA-256 bindings, uniform scale across all three orthographic views, 6-face STL wall thickness verification (`2.400 mm`), `+Z` overhang detection, unknown mass labeling, and panel containment for orthographic, isometric, and exploded views.
- `fleet-lantern/custom-carrier` round-trip rendering.
- Small, large, asymmetric tall, asymmetric flat, and occluded-face (`back_x_max` / `left_y_min`) enclosures verifying auto-fit, uniform scale, panel containment, STL wall measurements, and explicit `[occluded]` visibility markers.
- `fleet-lantern/negatives/obstructed-port` and shifted `OLED_WINDOW` diagnostic cards under `--show-diagnostics` (refused by default; stale digests refused in both modes).
- Refusal of stale manifest/STL/3MF digests, failed reports by default, wrong status (`warn`/`blocked`), wrong command, mismatched `project_id`/`project_revision`/`mesh_stats`, and files exceeding 4 MiB.

On a Linux x86_64 debug build (5 invocations each, byte-identical output on every mode):

- `fixtures/benchmarks/tier2-desk-console`:
  - Orthographic SVG (`2.818 px/mm`): `19,799` bytes (`94.4 ms` median including process startup and STL/3MF verification)
  - Orthographic + isometric + exploded SVG (`--isometric`, `434` visible STL triangles): `81,777` bytes (`99.0 ms` median)
  - Structured JSON (`--json --isometric`): `3,705` bytes (`96.3 ms` median)
  - Companion Markdown (`--markdown --isometric`): `2,596` bytes (`101.0 ms` median)
  - Offline self-contained HTML (`--html --isometric`): `86,991` bytes (`96.3 ms` median)
- `fixtures/fleet-lantern/negatives/obstructed-port` (`--show-diagnostics --isometric`, flagging `USB_C_UART` with `CAD_PORT_OBSTRUCTED`): `54,635` bytes SVG (`60.1 ms` median) and `59,930` bytes offline HTML (`61.8 ms` median).

Timing varies by platform and build profile (earlier Windows x64 debug measurements on the orthographic+isometric+exploded SVG were `55.2 ms` median). No human reader study has been run, and the example remains separate from CLI and MCP outputs.
