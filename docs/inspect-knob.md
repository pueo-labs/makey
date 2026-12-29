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
cargo run --locked -q -p makey-core --example inspect_knob -- --compare "$study"
printf '%s\n' "$study/out/overlay.svg" "$study/card.svg" "$study/card-iso.svg"
```

Reconstruction uses the normal local tool probes. The reader itself needs no external renderer. It accepts only a passing report, fixed paths, files up to 1 MiB each, unique observed dimensions with uncertainty and the current generator's exact 32-sector ASCII STL. It checks all three SHA-256 digests and the table against the report (and `--compare` additionally checks the `out/overlay.svg` digest). A digest binds files to a report. It cannot authenticate whoever produced that report.

The two outlines come from STL vertices. The section assumes the known cylindrical topology. Both views fit a 248-unit square using the larger of diameter and height, with an [SVG viewBox](https://www.w3.org/TR/SVG2/coords.html#ViewBoxAttribute) to preserve aspect ratio. Screen pixels have no physical calibration. Unresolved details or inconsistent evidence stop the command with a nonzero exit. Discard any redirected file on error.

Aligned means equality after formatting to four decimal places. Different highlights a changed dimension even within measurement uncertainty. For instance, the test requesting 20 mm depth in an 18 mm body reads back 16.8 mm after the generator preserves the cap. Neither result establishes fit, material, photo registration or printability.

## Baseline schematic vs inspection card (automated comparison)

`cargo test -p makey-core --example inspect_knob` (6 tests) compares the inspection card directly against the baseline schematic (`out/overlay.svg`, emitted by `format_overlay_svg`) on the exact same STL:

| Case (OD, H, Bore D, Bore Depth in mm) | Baseline `overlay.svg` viewport fit | Baseline uniform scale | Card viewport fit & uniform scale | Card status |
|---|---:|---:|---:|---|
| Valid fixture (`28.10, 18.05, 6.25, 10.20`) | Fits (`320x180`) | No (`3.0` vs `2.5` px/mm) | Fits, uniform | 4 Aligned, 0 Different |
| Small (`8.0, 6.0, 2.0, 3.0`) | Fits (`320x180`) | No (`3.0` vs `2.5` px/mm) | Fits, uniform | 4 Aligned, 0 Different |
| Large (`280.0, 180.0, 40.0, 100.0`) | Overflows both views | No (`3.0` vs `2.5` px/mm) | Fits, uniform | 4 Aligned, 0 Different |
| Asymmetric tall (`12.0, 80.0, 4.0, 30.0`) | Overflows side view | No (`3.0` vs `2.5` px/mm) | Fits, uniform | 4 Aligned, 0 Different |
| Asymmetric flat (`60.0, 12.0, 10.0, 6.0`) | Overflows both views | No (`3.0` vs `2.5` px/mm) | Fits, uniform | 4 Aligned, 0 Different |
| Planted depth mismatch (`28.0, 18.0, 6.0, 20.0`) | Byte-identical to `10.0 mm` bore | No (`3.0` vs `2.5` px/mm) | Fits, uniform | 3 Aligned, 1 Different (`16.8000`) |

- **Optional flags (`--isometric`, `--show-diagnostics`, `--json`):**
  - `--isometric` adds panel `03 Isometric preview (STL)` projecting the actual verified 256-triangle STL mesh with backface culling, painter depth sorting, neutral directional shading, and panel-bounds containment.
  - `--show-diagnostics` renders an explicit blocked/failed fallback card (for example on `fixtures/reconstruct/desk-knob-unobservable` with `RECON_UNOBSERVABLE_DIMENSION`, `2,560` bytes) bound to the `capture.json` SHA-256 without inventing geometry, while default mode and `--compare` still refuse blocked or failed reports.
  - `--json` outputs a structured summary with `Measured`, `Inferred`, and `Unknown` provenance tags, SHA-256 bindings, and viewport containment flags.
- **Negative controls:** `overlay.svg` embeds no SHA-256 digests and ignores bore depth. The inspection card distinguishes `Measured`, `Inferred (clamped)`, and `Unknown` properties (`physical fit`, `material`, `photo registration`, `print tolerance`), embeds Capture, Table, and STL SHA-256 digests, rejects stale digests on any input/artifact (even under `--show-diagnostics`, and `--compare` rejects stale `overlay.svg`), rejects files over 1 MiB, and refuses blocked reports by default.
- **Measured size, timing, and determinism (Windows x64 debug build):** On `desk-knob-valid`, the baseline schematic is `725` bytes, the orthographic inspection card is `4,074` bytes, and the orthographic+isometric card (`--isometric`, `96` visible STL triangles) is `17,801` bytes (`17,802` bytes with trailing newline). Five invocations of `inspect_knob --isometric` produced byte-identical SVG output with a median runtime of `19.7 ms` including process startup. Timing varies by machine.

## Companion enclosure card and remaining evaluation

A companion read-only example inspects verified multi-aperture enclosures such as `fixtures/benchmarks/tier2-desk-console`; see [docs/inspect-enclosure.md](inspect-enclosure.md).

No human reader evaluation has been run yet. Before promoting either inspection card beyond optional source examples, run an independent reader check comparing error rates and time on planted mismatches across platforms and evaluate whether an isometric view improves interpretation. Keep the original report authoritative and both examples separate from CLI and MCP outputs.
