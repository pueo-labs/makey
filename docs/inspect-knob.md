# Inspect the organizer knob locally

This optional source example compares the measured table with the STL written by the same reconstruction. The existing overlay is a fixed schematic. The card uses one uniform scale for the bottom outline and axial section, with a scale bar in mm. A dashed line marks each axis. The opening in the section shows where the bore stops.

Run from the repository root in a POSIX shell with Rust installed. Use a fresh local folder and a trusted checkout.

```sh
set -eu
study=$(mktemp -d)
cp fixtures/reconstruct/desk-knob-valid/capture.json "$study/capture.json"
cargo run --locked -q --bin makey -- --json --project-root "$study" reconstruct --capture capture.json --out out > "$study/report.json"
cargo run --locked -q -p makey-core --example inspect_knob -- "$study" > "$study/card.svg"
cargo run --locked -q -p makey-core --example inspect_knob -- --isometric "$study" > "$study/card-iso.svg"
cargo run --locked -q -p makey-core --example inspect_knob -- --json --isometric "$study"
cargo run --locked -q -p makey-core --example inspect_knob -- --markdown --isometric "$study" > "$study/card.md"
cargo run --locked -q -p makey-core --example inspect_knob -- --html --isometric "$study" > "$study/card.html"
cargo run --locked -q -p makey-core --example inspect_knob -- --compare "$study"
printf '%s\n' "$study/out/overlay.svg" "$study/card.svg" "$study/card-iso.svg" "$study/card.md" "$study/card.html"
```

Reconstruction uses the normal local tool probes. The reader itself needs no external renderer. It accepts only a passing report, fixed paths, files up to 1 MiB each, unique observed dimensions with uncertainty and the current generator's exact 32-sector ASCII STL. It checks all three SHA-256 digests and the table against the report (and `--compare` additionally checks the `out/overlay.svg` digest). A digest binds files to a report. It cannot authenticate whoever produced that report.

The two outlines come from STL vertices. The section assumes the known cylindrical topology. Both views fit a 248-unit square using the larger of diameter and height, with an [SVG viewBox](https://www.w3.org/TR/SVG2/coords.html#ViewBoxAttribute) to preserve aspect ratio. Screen pixels have no physical calibration. Unresolved details or inconsistent evidence stop the command with a nonzero exit. Discard any redirected file on error.

Aligned means equality after formatting to four decimal places. Different highlights a changed dimension even within measurement uncertainty. For instance, the test requesting 20 mm depth in an 18 mm body reads back 16.8 mm after the generator preserves the cap. Neither result establishes fit, material, photo registration or printability.

## Baseline schematic vs inspection card (automated comparison)

`cargo test -p makey-core --example inspect_knob` (7 tests) compares the inspection card directly against the baseline schematic (`out/overlay.svg`, emitted by `format_overlay_svg`) on the exact same STL and verifies geometry metrics and companion exports:

| Case (OD, H, Bore D, Bore Depth in mm) | Baseline `overlay.svg` viewport fit | Baseline uniform scale | Card viewport fit & uniform scale | Card status |
|---|---:|---:|---:|---|
| Valid fixture (`28.10, 18.05, 6.25, 10.20`) | Fits (`320x180`) | No (`3.0` vs `2.5` px/mm) | Fits, uniform | 4 Aligned, 0 Different |
| Small (`8.0, 6.0, 2.0, 3.0`) | Fits (`320x180`) | No (`3.0` vs `2.5` px/mm) | Fits, uniform | 4 Aligned, 0 Different |
| Large (`280.0, 180.0, 40.0, 100.0`) | Overflows both views | No (`3.0` vs `2.5` px/mm) | Fits, uniform | 4 Aligned, 0 Different |
| Asymmetric tall (`12.0, 80.0, 4.0, 30.0`) | Overflows side view | No (`3.0` vs `2.5` px/mm) | Fits, uniform | 4 Aligned, 0 Different |
| Asymmetric flat (`60.0, 12.0, 10.0, 6.0`) | Overflows both views | No (`3.0` vs `2.5` px/mm) | Fits, uniform | 4 Aligned, 0 Different |
| Planted depth mismatch (`28.0, 18.0, 6.0, 20.0`) | Byte-identical to `10.0 mm` bore | No (`3.0` vs `2.5` px/mm) | Fits, uniform | 3 Aligned, 1 Different (`16.8000`) |

- **Computed geometry and tolerance metrics:** Every passing card computes bounding box, watertight signed volume (`mm3` / `cm3`), surface area (`mm2`), radial wall and top cap thickness directly from verified STL vertices, `+Z` downward overhang facets exceeding `45 deg` (catching the 32-triangle `90.0 deg` bore ceiling), declared FDM/CNC tolerances, and mating shaft clearance deltas when present, while marking `Part mass` explicitly `Unknown` because material density and infill are not bound in CAD artifacts.
- **Optional flags (`--isometric`, `--show-diagnostics`, `--json`, `--markdown`, `--html`):**
  - `--isometric` adds panel `03 Isometric preview (STL)` projecting the actual verified 256-triangle STL mesh with backface culling, painter depth sorting, neutral directional shading, and panel-bounds containment.
  - `--show-diagnostics` renders an explicit blocked/failed fallback card (for example on `fixtures/reconstruct/desk-knob-unobservable` with `RECON_UNOBSERVABLE_DIMENSION`, `2,561` bytes SVG) bound to the `capture.json` SHA-256 without inventing geometry, while default mode and `--compare` still refuse blocked or failed reports.
  - `--json`, `--markdown`, and `--html` emit deterministic companion formats with `Measured`, `Inferred`, and `Unknown` provenance tags, STL geometry metrics, and SHA-256 bindings. The `--html` card is a self-contained offline HTML5 page embedding the exact SVG with zero scripts and zero external resource links.
- **Negative controls:** `overlay.svg` embeds no SHA-256 digests and ignores bore depth. The inspection card distinguishes `Measured`, `Inferred (clamped)`, and `Unknown` properties (`physical fit`, `material`, `mass`, `photo registration`, `print tolerance`), embeds Capture, Table, and STL SHA-256 digests, rejects stale digests on any input/artifact (even under `--show-diagnostics`, and `--compare` rejects stale `overlay.svg`), rejects files over 1 MiB, and refuses blocked reports by default.
- **Measured size, timing, and determinism (Linux x86_64 debug build, 5 runs each):** On `desk-knob-valid`, every format produced byte-identical output across 5 invocations:
  - Orthographic SVG: `4,410` bytes (`16.3 ms` median including process startup)
  - Orthographic + isometric SVG (`--isometric`, `96` visible STL triangles): `18,137` bytes (`20.5 ms` median)
  - Structured JSON (`--json --isometric`): `3,172` bytes (`17.6 ms` median)
  - Companion Markdown (`--markdown --isometric`): `2,317` bytes (`17.3 ms` median)
  - Offline self-contained HTML (`--html --isometric`): `22,983` bytes (`16.4 ms` median)
  - Blocked diagnostic fallback on `desk-knob-unobservable` (`--show-diagnostics`): `2,561` bytes SVG / `1,660` bytes Markdown / `6,492` bytes HTML (`3.5` to `4.2 ms` median)
  - Baseline `out/overlay.svg` remains `725` bytes unchanged. Timing varies by platform and build profile (earlier Windows x64 debug measurements on the orthographic+isometric SVG were `19.7 ms` median).

## Companion enclosure card and remaining evaluation

A companion read-only example inspects verified multi-aperture enclosures such as `fixtures/benchmarks/tier2-desk-console`; see [docs/inspect-enclosure.md](inspect-enclosure.md).

No human reader evaluation has been run yet. Before promoting either inspection card beyond optional source examples, run an independent reader check comparing error rates and time on planted mismatches across platforms and evaluate whether an isometric view improves interpretation. Keep the original report authoritative and both examples separate from CLI and MCP outputs.
