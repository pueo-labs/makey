# Inspect the organizer knob locally

This optional source example compares the measured table with the STL written by the same reconstruction. The existing overlay is a fixed schematic. The card uses one uniform scale for the bottom outline and axial section, with a scale bar in mm. A dashed line marks each axis. The opening in the section shows where the bore stops.

Run from the repository root in a POSIX shell with Rust installed. Use a fresh local folder and a trusted checkout.

```sh
set -eu
study=$(mktemp -d)
cp fixtures/reconstruct/desk-knob-valid/capture.json "$study/capture.json"
cargo run --locked -q --bin makey -- --json --project-root "$study" reconstruct --capture capture.json --out out > "$study/report.json"
cargo run --locked -q -p makey-core --example inspect_knob -- "$study" > "$study/card.svg"
printf '%s\n' "$study/out/overlay.svg" "$study/card.svg"
```

Reconstruction uses the normal local tool probes. The reader itself needs no external renderer. It accepts only a passing report, fixed paths, files up to 1 MiB each, unique observed dimensions with uncertainty and the current generator's exact 32-sector ASCII STL. It checks all three SHA-256 digests and the table against the report. A digest binds files to a report. It cannot authenticate whoever produced that report.

The two outlines come from STL vertices. The section assumes the known cylindrical topology. Both views fit a 248-unit square using the larger of diameter and height, with an [SVG viewBox](https://www.w3.org/TR/SVG2/coords.html#ViewBoxAttribute) to preserve aspect ratio. Screen pixels have no physical calibration. Unresolved details or inconsistent evidence stop the command with a nonzero exit. Discard any redirected file on error.

Aligned means equality after formatting to four decimal places. Different highlights a changed dimension even within measurement uncertainty. For instance, the test requesting 20 mm depth in an 18 mm body reads back 16.8 mm after the generator preserves the cap. Neither result establishes fit, material, photo registration or printability.

## Evaluation and next step

On one Windows debug build the fixture yielded a 725-byte baseline and a 3,879-byte card. Ten reader invocations gave identical SVG bytes and a median of 43 ms including process startup. Timing varies by machine. Run `cargo test -p makey-core --example inspect_knob` for round-trip, rescaling, changed-depth and rejected evidence cases.

Before extending this to enclosures, compare independent readers' ability to find a planted depth mismatch with each view of the same artifact. Record errors and time. Check legibility on other platforms and whether a third isometric view improves interpretation. Keep the original report authoritative and the experiment separate from CLI and MCP outputs.
