# ADR-0002: Generate builds from a parts list and let real tools judge them

- **Status:** Accepted, 2027-01-01

## Context

Version 0.5 could check a finished design but not make one. Running KiCad 10 on its example boards showed that they do not open, and its cases have no lid. Checks written alongside the files they check had agreed with them.

## Decision

1. A person or agent supplies a short parts list and the program's behaviour. Makey works out pins, addresses, power, geometry and boards. The agent never writes those files.
2. Parts data comes from the makers' board files, each pinned to a commit and hash.
3. The judge is a different program from the author: KiCad for boards, a compiler and emulator for firmware, a slicer for prints. The fit check is ours, and shares no geometry code with the generator.
4. A check that did not run is `skipped` and makes the result not ready.
5. `app.cpp` belongs to the person and is never overwritten.
6. Routing is done by Freerouting, as ADR-0001 rejected writing a router.

## Consequences

- Only parts in the library can be used. Adding one needs its board file, a driver and tests.
- Full checks need about 6 GB of free tools, and Linux for now.
- `makey.project.json` and its checks stay for hand-made designs.
