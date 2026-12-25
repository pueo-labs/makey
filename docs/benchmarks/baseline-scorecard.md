# Makey Offline Benchmark Scorecard

- **Harness:** `makey-deterministic-cli`
- **Model / Baseline:** `human-authored-deterministic-baseline`
- **Inference Cost:** `$0.00`
- **Positive Gates Passed:** `5/5`
- **Injected Defects Caught:** `8/8`
- **Total Gates Passed:** `13/13`
- **Total Elapsed Time:** `5454 ms`

| Gate | Tier | Kind | Status | Expected | Observed | Duration |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| `fixtures/fleet-lantern/baseline-no-pcb` | `tier1_lantern` | `positive` | **PASS** | `plan+check+estimate+preview=Pass` | `Pass` | 1286 ms |
| `fixtures/fleet-lantern/custom-carrier` | `tier1_lantern` | `positive` | **PASS** | `plan+check+estimate+preview=Pass` | `Pass` | 1392 ms |
| `tier1_deterministic_zip` | `tier1_lantern` | `positive` | **PASS** | `identical zip_sha256` | `eaf87c3fe366cf7037fa2a5b9611f24730f145cb199bd8bf1056faa5397d7b51` | 379 ms |
| `fixtures/benchmarks/tier2-desk-console` | `tier2_desk_console` | `positive` | **PASS** | `plan+check+estimate+preview+export=Pass` | `Pass` | 1711 ms |
| `fixtures/fleet-lantern/negatives/open-connection` | `tier1_lantern` | `negative_defect` | **PASS** | `EDA_OPEN_CONNECTION` | `EDA_OPEN_CONNECTION` | 75 ms |
| `fixtures/fleet-lantern/negatives/footprint-mismatch` | `tier1_lantern` | `negative_defect` | **PASS** | `EDA_FOOTPRINT_MISMATCH` | `EDA_FOOTPRINT_MISMATCH,EDA_FOOTPRINT_MISMATCH` | 73 ms |
| `fixtures/fleet-lantern/negatives/obstructed-port` | `tier1_lantern` | `negative_defect` | **PASS** | `CAD_PORT_OBSTRUCTED` | `CAD_PORT_OBSTRUCTED` | 69 ms |
| `fixtures/fleet-lantern/negatives/stale-export` | `tier1_lantern` | `negative_defect` | **PASS** | `BUNDLE_STALE_EXPORT` | `BUNDLE_STALE_EXPORT,BUNDLE_STALE_EXPORT,BUNDLE_STALE_EXPORT,BUNDLE_STALE_EXPORT,BUNDLE_STALE_EXPORT,BUNDLE_STALE_EXPORT,BUNDLE_STALE_EXPORT` | 88 ms |
| `fixtures/benchmarks/tier2-negatives/oled-i2c-open` | `tier2_desk_console` | `negative_defect` | **PASS** | `EDA_OPEN_CONNECTION` | `EDA_OPEN_CONNECTION,EDA_OPEN_CONNECTION` | 103 ms |
| `fixtures/benchmarks/tier2-negatives/voltage-rating-violation` | `tier2_desk_console` | `negative_defect` | **PASS** | `EDA_RATING_VIOLATION` | `EDA_RATING_VIOLATION` | 104 ms |
| `fixtures/reconstruct/desk-knob-valid` | `reconstruct` | `positive` | **PASS** | `Pass None` | `Pass` | 74 ms |
| `fixtures/reconstruct/desk-knob-unobservable` | `reconstruct` | `negative_defect` | **PASS** | `Blocked Some("RECON_UNOBSERVABLE_DIMENSION")` | `Blocked` | 51 ms |
| `fixtures/reconstruct/esp32c6-blind-variant-swap` | `reconstruct` | `negative_defect` | **PASS** | `Fail Some("BOARD_VARIANT_MISMATCH")` | `Fail` | 41 ms |

## Explicit Unknowns & Coverage Limits

- External GUI tool fidelity (kicad-cli DRC, FreeCAD STEP, Bambu Studio G-code) not executed where binaries are absent.
- Local Qwen-family checkpoint and user-authorized frontier harness comparative runs remain to be executed when explicitly authorized.
- Physical bench electrical bring-up, RF/EMC measurements, and real print tolerances require separate hardware authorization.
