# Can a thin rib escape a port clearance check?

Yes. The shipped sampling pattern missed 59 of 72 held-out obstructions.
Adding more rays still missed 54. A triangle test caught all 72 in this
restricted experiment. **The shipping verifier still samples rays.** A clean
report cannot establish that an entire connector or button path is clear.

## Reproduce

Run from the repository root with the Rust toolchain. No generator, network
service, external CAD tool or model is needed once Cargo dependencies are cached.

    cargo test --release -p makey-core --lib clearance_study -- --nocapture --test-threads=1

The [recipe](../../crates/makey-core/src/cad/clearance_study.rs) constructs
four frame rails around a 9 mm window in a 2 mm wall. Each target is an 8 mm
square or an 8 mm diameter disk. The obstruction is 0.08 mm wide and crosses
the aperture midline. For each of twelve positions per family, check a clear
window, a blocked twin, a rib outside the target and a window translated 2 mm
with its target. A second set of twelve offsets per family was reserved for
the held-out run. These deliberate narrow cases measure blind spots, not
their frequency in user designs.

Labels come from the specified solids before triangulation. At mid-depth the
horizontal section through the center must meet a blocking rib because every
rib spans that line. The frame stays outside. Check the section against the
declared case independently of the three algorithms. A separate boundary
test treats tangency and intrusion below 0.01 mm as clear for this experiment.
The candidate includes contact with the 0.01 mm inset. No scored case lies
in that band.

## Held-out measurements

Windows x64, release mode, one test thread. Columns show missed obstructions
out of 12 and p95 microseconds per parsed mesh. All methods returned zero
false alarms on 36 controls per family. Development misses were 10, 10 and 0
respectively for each family.

| Face | Fixed | Dense | Triangle |
|---|---:|---:|---:|
| Front X min | 10 / 7.5 | 9 / 47.4 | 0 / 1.2 |
| Back X max | 10 / 7.7 | 9 / 50.5 | 0 / 1.3 |
| Left Y min | 10 / 7.5 | 9 / 48.4 | 0 / 1.2 |
| Right Y max | 10 / 7.5 | 9 / 48.4 | 0 / 1.2 |
| Top Z max | 10 / 7.7 | 9 / 51.0 | 0 / 1.3 |
| Top button | 9 / 3.6 | 9 / 30.2 | 0 / 1.2 |

Each family has 384 timing samples per method. Parse STL and 3MF separately,
use two or four triangles per quad and test both orders. Count each design
once. There were zero format, order or resolution disagreements in every
family. Changing just one export in either direction flagged only that
export in all six triangle tests. Peak allocated triangle buffer per mesh
was 9,216 bytes in each family. Checks allocate no additional heap storage.
Measurements exclude parsing, fixture generation, test bookkeeping and
process overhead. Timing varies with machine load and is descriptive only.

## Decision

Method 0 uses the production ray intersection with the current nine or five
sample positions. Method 1 samples a 0.9 mm grid inside the aperture.
Method 2 rejects disjoint bounding boxes, then uses separating axes for
squares and edge distance plus center containment for disks. It met the
miss, false alarm and time goals on these wall sections.

Keep method 2 experimental. Every triangle here already lies within the
wall slab. Before changing production, clip arbitrary triangles to depth,
test ribs behind the opening and angled faces, and validate the tolerance
against exported round apertures. Projection alone can flag unrelated
interior features. This study cannot certify physical fit or fabrication.
