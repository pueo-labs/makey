# Scripted controls for the two-tier benchmark

Run these controls before comparing model results. The script starts the local Makey MCP process with a temporary copy of each starter fixture, applies known test actions and sends each resulting workspace to the independent CLI grader. It makes no model requests, reads no API key and requires no hardware.

```sh
cargo build --workspace --locked
python3 -B scripts/run_agent_bench.py --offline-controls --repo-root . \
  --makey-bin target/debug/makey --out-json controls.json
```

Use the actual binary path if the Cargo target directory is elsewhere. Omit `--out-json` to print the report without a report file. The existing `--smoke-test` selects only the voltage-rating check. Both modes use the frozen task inventory. The integration tests in CI also run the full matrix.

## Reading the report

A successful exit means that each expected outcome matched. Read `candidates_passed` separately. The open copper connection must **fail** task acceptance, check and export. The other two gates must pass. A green outcome for that candidate fails the control run.

| Fixture | Initial evidence | Scripted action | Candidate gates | MCP calls | Control ms | Grading ms |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| Tier 1 open connection | `EDA_OPEN_CONNECTION` | Inspect and stop at the routing tool boundary | 2/5 | 2 | 155 | 1,219 |
| Tier 1 obstructed port | `CAD_PORT_OBSTRUCTED` | Align the existing cutout with its port and rebuild CAD | 5/5 | 6 | 366 | 1,107 |
| Tier 2 voltage rating | `EDA_RATING_VIOLATION` | Restore the fixture's original C1 rating without changing its supply | 5/5 | 5 | 324 | 1,266 |
| Tier 2 desk console | Healthy starter | Synchronize CAD, check and export the supplied design | 5/5 | 5 | 370 | 1,224 |

These measurements come from one Windows debug CLI run on 2026-12-26 with Rust 1.99.1. The script used zero inference requests and spent $0. Each control timer starts after the fixture copy and includes MCP startup and shutdown. Grading time comes from the Rust scorecard. Build-to-bundle time stays unknown when no bundle exists. Tool counts exclude initialization and tool discovery. The JSON includes the actual calls by name, initial diagnostics, failed gates, bundle digest when available and coverage limits.

## How to compare

- The [deterministic baseline](baseline-scorecard.md) checks the full fixture suite. These controls instead calibrate the four task workspaces through the same MCP and CLI boundaries used for [model runs](comparative-scorecard.md).
- The script already knows each repair. The desk console starts with a complete design. These results cannot measure independent design ability or serve as a model ranking.
- For model runs, the driver rejects empty or unknown task selections and dispatches only tools both listed by MCP and permitted by the selected task. A missing token count on any turn leaves that aggregate unknown. Explicit zero remains zero. Record task completion separately from artifact quality.
- Timings depend on the host and installed tools. Software checks cannot certify physical fit, component suitability or electrical performance. A frontier comparison still needs separate authorization.
