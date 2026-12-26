# Makey Offline Benchmark Scorecard

- **Harness:** `makey-deterministic-cli`
- **Model / Baseline:** `human-authored-deterministic-baseline`
- **Inference Cost:** `$0.00`
- **Positive Gates Passed:** `5/5`
- **Injected Defects Caught:** `8/8`
- **Total Gates Passed:** `13/13`
- **Grading / Suite Elapsed Time:** `33897 ms`
- **Build-to-Bundle Elapsed Time:** `unknown (pre-authored / not supplied)`

| Gate | Tier | Kind | Status | Expected | Observed | Duration |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| `fixtures/fleet-lantern/baseline-no-pcb` | `tier1_lantern` | `positive` | **PASS** | `plan+check+estimate+preview=Pass` | `Pass` | 4488 ms |
| `fixtures/fleet-lantern/custom-carrier` | `tier1_lantern` | `positive` | **PASS** | `plan+check+estimate+preview=Pass` | `Pass` | 4763 ms |
| `tier1_deterministic_zip` | `tier1_lantern` | `positive` | **PASS** | `identical zip_sha256` | `eaf87c3fe366cf7037fa2a5b9611f24730f145cb199bd8bf1056faa5397d7b51` | 1357 ms |
| `fixtures/benchmarks/tier2-desk-console` | `tier2_desk_console` | `positive` | **PASS** | `plan+check+estimate+preview+export=Pass` | `Pass` | 15826 ms |
| `fixtures/fleet-lantern/negatives/open-connection` | `tier1_lantern` | `negative_defect` | **PASS** | `EDA_OPEN_CONNECTION` | `EDA_OPEN_CONNECTION` | 289 ms |
| `fixtures/fleet-lantern/negatives/footprint-mismatch` | `tier1_lantern` | `negative_defect` | **PASS** | `EDA_FOOTPRINT_MISMATCH` | `EDA_FOOTPRINT_MISMATCH,EDA_FOOTPRINT_MISMATCH` | 291 ms |
| `fixtures/fleet-lantern/negatives/obstructed-port` | `tier1_lantern` | `negative_defect` | **PASS** | `CAD_PORT_OBSTRUCTED` | `CAD_PORT_OBSTRUCTED` | 370 ms |
| `fixtures/fleet-lantern/negatives/stale-export` | `tier1_lantern` | `negative_defect` | **PASS** | `BUNDLE_STALE_EXPORT` | `BUNDLE_STALE_EXPORT,BUNDLE_STALE_EXPORT,BUNDLE_STALE_EXPORT,BUNDLE_STALE_EXPORT,BUNDLE_STALE_EXPORT,BUNDLE_STALE_EXPORT,BUNDLE_STALE_EXPORT` | 744 ms |
| `fixtures/benchmarks/tier2-negatives/oled-i2c-open` | `tier2_desk_console` | `negative_defect` | **PASS** | `EDA_OPEN_CONNECTION` | `EDA_OPEN_CONNECTION,EDA_OPEN_CONNECTION` | 416 ms |
| `fixtures/benchmarks/tier2-negatives/voltage-rating-violation` | `tier2_desk_console` | `negative_defect` | **PASS** | `EDA_RATING_VIOLATION` | `EDA_RATING_VIOLATION` | 514 ms |
| `fixtures/reconstruct/desk-knob-valid` | `reconstruct` | `positive` | **PASS** | `Pass None` | `Pass` | 854 ms |
| `fixtures/reconstruct/desk-knob-unobservable` | `reconstruct` | `negative_defect` | **PASS** | `Blocked Some("RECON_UNOBSERVABLE_DIMENSION")` | `Blocked` | 247 ms |
| `fixtures/reconstruct/esp32c6-blind-variant-swap` | `reconstruct` | `negative_defect` | **PASS** | `Fail Some("BOARD_VARIANT_MISMATCH")` | `Fail` | 3728 ms |

## Explicit Unknowns & Coverage Limits

- A generated bundle and successful print preparation do not establish physical fit, electrical bring-up, or RF/EMC compliance.
- Pre-authored fixture suite measures verification/grading elapsed time only (build_to_bundle_elapsed_ms is unknown for static baseline fixtures).
- External GUI tool fidelity (kicad-cli DRC, FreeCAD STEP, Bambu Studio G-code) depends on host binaries.
- Frontier harness comparative run remains pending explicit user authorization.
