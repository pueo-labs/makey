# Can a thin rib escape a port clearance check?

Yes. The shipped sampling pattern missed 59 of 72 held-out obstructions.
Adding more rays still missed 54. A triangle test caught all 72 in this
restricted experiment. The original experiment is recorded below.
The [current verifier](#depth-aware-verifier) also checks partial wall
intersections, including triangles whose vertices all lie outside the wall.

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

Method 0 uses the original ray intersection with the current nine or five
sample positions. Method 1 samples a 0.9 mm grid inside the aperture.
Method 2 rejects disjoint bounding boxes, then uses separating axes for
squares and edge distance plus center containment for disks. It met the
miss, false alarm and time goals on these wall sections.

Method 2 remains experimental. Every triangle here already lies within the
wall slab. Before changing production, clip arbitrary triangles to depth,
test ribs behind the opening and angled faces, and validate the tolerance
against exported round apertures. Projection alone can flag unrelated
interior features. This study cannot certify physical fit or fabrication.

## Depth-aware verifier

Method 3 runs the production [corridor check](../../crates/makey-core/src/cad/corridor.rs).
It clips each mesh triangle between the outer face and the inner wall plane
before projecting it. This prevents an angled face behind the wall from
blocking an otherwise clear port in projection. No heap allocation is needed
for the at most five vertices after clipping. The old ray code runs only in
the test comparison.

For rectangular plugs the verifier checks the required width and height
at the port center. For round buttons it checks the inscribed disk of the
32-sided polygon used by the OpenSCAD exporter. Each side allows 0.01 mm
for coordinate rounding, capped at 5% of the full span. Contact with the
remaining region counts as an obstruction. Material in the rim allowance
can therefore go unreported. This is independent of the design's print
tolerance and says nothing about a cable bend, plug insertion outside the
wall, solid containment without surface contact or actual printed fit.

In the release-mode rerun the production check found all 72 held-out
obstructions with no false alarms on 216 controls. The six p95 times, in
table order, were 1.4, 1.5, 1.6, 1.5, 1.5 and 1.4 microseconds. Fixed rays
took 5.4, 5.2, 5.4, 5.4, 5.3 and 2.4 microseconds in the same run. These
cases had already been used to evaluate method 2.

A separate desk-console regression changes just the 3MF file, moving the
display cutout by 1.2 mm and the shaft by 0.5 mm. The old verifier reported
neither obstruction. The new one identifies both by name and export path
and leaves the valid STL alone. Separate round-trip tests check 32-sided
button walls in both formats at zero and 0.2 mm displacement.
