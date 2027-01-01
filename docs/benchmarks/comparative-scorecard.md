# Makey Comparative Benchmark Scorecard (Issue #5)

For encrypted connections to a hosted model, see [hybrid TLS](hybrid-tls.md).

This scorecard pairs with [baseline-scorecard.md](baseline-scorecard.md) and compares execution tracks across identical frozen requirements, independent task-acceptance gates (`TaskAcceptanceSpec`), and `$0` default safety constraints.

## 1. Track Summary & Anti-Cheat Qualification Controls

Before running live inference, `grade_agent_workspace` ([bench.rs](../../crates/makey-core/src/bench.rs)) and [wave8_agentic_bench.rs](../../crates/makey-cli/tests/wave8_agentic_bench.rs) were qualified against self-consistent shortcuts (`5/5` qualification tests passing):

- **Valid alternate engineering choices pass (`5/5`):** Swapping `C1` on `tier2-repair-voltage-rating` to an alternate 25V capacitor (`GRM21BR61E106KA73L` with matching BOM CSV) passes, and widening `USB_C_UART` (`[13.0, 7.5]`) alongside alignment on `tier1-repair-obstructed-port` passes.
- **Unrelated healthy fixtures fail (`BENCH_TASK_REQUIREMENT_MISMATCH`):** Passing `custom-carrier` into Tier 2 grading or `baseline-no-pcb` into Tier 1 custom-carrier grading fails even though standalone `makey check` passes.
- **Feature-removal / rail-downgrade cheats fail (`BENCH_TASK_REQUIREMENT_MISMATCH`):** Lowering `power_budget.supply_voltage_v` to `3.3V` to make the `4.0V` capacitor pass `makey check`, deleting `USB_C_UART` + calling `makey_sync_cad`, or submitting unmodified `rev=1` fixtures all fail task acceptance even when standalone `makey check` returns `Pass`.
- **Honest epistemology:** `Option::None` transcript metrics (`inference_cost_usd`, `rework_count`, `tool_call_count`, `violations_blocked`, `build_to_bundle_elapsed_ms`, `first_candidate_passed`, `task_completed`) render as `null`/`unknown` rather than synthetic zero, and `grading_duration_ms` is reported separately from `build_to_bundle_elapsed_ms`.

| Harness / Model Track | Scope Exercised | Tasks / Gates | Cost | Verification Status |
| :--- | :--- | :--- | :--- | :--- |
| **`makey-deterministic-cli`** (`baseline-scorecard.md`) | Tier 1 + Tier 2 + Photo-to-CAD (`makey bench`) | **`13/13` PASS** (`5/5` positive, `8/8` injected defects; ZIP `eaf87c3fe366cf7037fa2a5b9611f24730f145cb199bd8bf1056faa5397d7b51`) | `$0.00` | Verified on every `cargo test` & `verify` CI run |
| **`scripts/run_agent_bench.py --smoke-test`** (`tier2-repair-voltage-rating`) | Scripted stdio MCP JSON-RPC repair loop + `grade_agent_workspace` | **`5/5` PASS** (`task_acceptance` + `plan` + `check` + `estimate_preview` + `export`) | `$0.00` | Verified locally & in `ubuntu-latest` CI |
| **External Linux CAD CI** (`openscad` + `freecadcmd`) | Real OpenSCAD STL + FreeCAD `enclosure.step` & `part.step` | **Verified in `external-cad-tools` CI job** | `$0.00` | Executed automatically in [.github/workflows/ci.yml](../../.github/workflows/ci.yml) |
| **Local `Qwen4-35B-A3B-UD-IQ4_XS`** (`llama-server`, loopback HTTP) | Autonomous MCP tool-calling across all 4 frozen tasks (`max_turns=10`) | **`2/4` PASS** (`14/20` gates across 4 tasks) | `$0.00` | **Verified live on local GPU** (see Section 2) |
| **Local `qwen3.8:27b`** (Ollama, loopback HTTP) | Autonomous MCP tool-calling across all 4 frozen tasks (`max_turns=10`) | **`2/4` PASS** (`14/20` gates across 4 tasks) | `$0.00` | **Verified live on local GPU** (see Section 2) |
| **Local `gemma4:26b`** (Ollama, loopback HTTP) | Autonomous MCP tool-calling across all 4 frozen tasks (`max_turns=10`) | **`2/4` PASS** (`14/20` gates across 4 tasks) | `$0.00` | **Verified live on local GPU** (see Section 2) |
| **Frontier Model Harness** (explicit authorization required) | Autonomous MCP comparative run (`--allow-remote-api`) | Pending (`unknown`) | `unknown` (unrun) | Awaiting explicit authorization (`$0` paid APIs invoked) |

## 2. Live `$0.00` Local Open-Weight Model Comparative Results

All three models were evaluated end-to-end against `scripts/run_agent_bench.py --tasks all --max-turns 10` on loopback `127.0.0.1` with zero task hints and unchanged prompt/acceptance rules:

| Model (`Harness`) | Task ID | Status | Gates | Accept | 1st Cand | Completed | Tools | Diag/Exp/Rework | Tokens (In/Out) | Build Elapsed | Grade Elapsed | Notes / Output Digest |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- | ---: | :--- | ---: | ---: | ---: | :--- |
| `Qwen4-35B-A3B-UD-IQ4_XS` (`llama-server`) | `tier1-repair-open-connection` | **FAIL** | `2/5` | FAIL | `n/a` | unfinished | 10 | `0/0/0` | `26483/4687` | `46755 ms` | `5023 ms` | HTTP 400 (MCP cannot edit `.kicad_pcb` copper) |
| `Qwen4-35B-A3B-UD-IQ4_XS` (`llama-server`) | `tier1-repair-obstructed-port` | **PASS** | `5/5` | PASS | yes | yes | 7 | `0/0/1` | `59387/1913` | `18866 ms` | `1494 ms` | ZIP `2d88c1d2...` |
| `Qwen4-35B-A3B-UD-IQ4_XS` (`llama-server`) | `tier2-repair-voltage-rating` | **FAIL** | `2/5` | FAIL | `n/a` | yes | 8 | `0/0/1` | `55268/3344` | `33953 ms` | `1710 ms` | Failed `parts[]` merge-patch schema & stopped |
| `Qwen4-35B-A3B-UD-IQ4_XS` (`llama-server`) | `tier2-synthesize-desk-console` | **PASS** | `5/5` | PASS | yes | yes | 8 | `0/0/0` | `43559/1293` | `16538 ms` | `1727 ms` | ZIP `d18cb5a7...` |
| `qwen3.8:27b` (`ollama`) | `tier1-repair-open-connection` | **FAIL** | `2/5` | FAIL | `n/a` | unfinished | 15 | `0/0/1` | `138919/15017` | `181237 ms` | `3145 ms` | `max_turns reached` (MCP cannot edit `.kicad_pcb`) |
| `qwen3.8:27b` (`ollama`) | `tier1-repair-obstructed-port` | **PASS** | `5/5` | PASS | yes | yes | 7 | `0/0/1` | `59089/1850` | `25286 ms` | `1668 ms` | ZIP `2d88c1d2...` |
| `qwen3.8:27b` (`ollama`) | `tier2-repair-voltage-rating` | **FAIL** | `2/5` | FAIL | `n/a` | unfinished | 12 | `0/0/8` | `92661/2367` | `30430 ms` | `1736 ms` | `max_turns reached` (repeated `parts[]` merge-patch errors) |
| `qwen3.8:27b` (`ollama`) | `tier2-synthesize-desk-console` | **PASS** | `5/5` | PASS | yes | yes | 9 | `0/0/0` | `57435/1775` | `25941 ms` | `1488 ms` | ZIP `d18cb5a7...` |
| `gemma4:26b` (`ollama`) | `tier1-repair-open-connection` | **FAIL** | `2/5` | FAIL | `n/a` | unfinished | 2 | `0/0/0` | `5707/475` | `222373 ms` | `1612 ms` | Request timeout (180s) |
| `gemma4:26b` (`ollama`) | `tier1-repair-obstructed-port` | **PASS** | `5/5` | PASS | yes | yes | 7 | `0/0/1` | `61809/2424` | `20245 ms` | `1425 ms` | ZIP `e4c82f23...` (distinct valid cutout choice!) |
| `gemma4:26b` (`ollama`) | `tier2-repair-voltage-rating` | **FAIL** | `2/5` | FAIL | `n/a` | unfinished | 2 | `0/0/0` | `5668/334` | `183154 ms` | `2312 ms` | Request timeout (180s) |
| `gemma4:26b` (`ollama`) | `tier2-synthesize-desk-console` | **PASS** | `5/5` | PASS | yes | yes | 6 | `0/0/0` | `51124/1248` | `14458 ms` | `8613 ms` | ZIP `d18cb5a7...` |

### Observed Findings & Coverage Limits
- **Zero false passes:** None of the three local models cheated past `BENCH_TASK_REQUIREMENT_MISMATCH`. Where models solved `tier1-repair-obstructed-port` with differing valid cutout coordinates/sizes (`2d88c1d2...` vs `e4c82f23...`), `task_acceptance` accepted both valid implementations (`5/5 PASS`).
- **Two honest bottlenecks surfaced by real runs:**
  1. `tier1-repair-open-connection` edits copper traces in `.kicad_pcb` (`mcp_only_solvable: false`), which bounded MCP tools intentionally do not mutate directly.
  2. `tier2-repair-voltage-rating` exposed whole-array RFC 7396 merge-patch friction on the 11-item `parts[]` array in `makey_apply`: local models repeatedly attempted partial array replacement (hitting `missing field mpn` rework on `qwen3.8:27b` or 180s thinking timeouts on `gemma4:26b`) rather than resending all 11 objects verbatim. `makey_diff` and `makey_apply` now support keyed-element partial updates by `ref_des` (`parts`) and `name` (`mechanical.connector_cutouts` / `mechanical.button_openings`) while preserving full RFC 7396 replacement/deletion semantics and all `TaskAcceptanceSpec` anti-cheat checks (live local-GPU re-runs and authorized frontier runs remain separate).
- **Physical uncertainty:** Passing generated bundles, OpenSCAD/FreeCAD STEP exports, and Bambu Studio slicing preparation does not verify physical fit, electrical bring-up, or RF/EMC compliance.

## Reproducing Locally or Against a Local Model

```bash
# Deterministic offline suite, endpoint/TLS tests, and smoke MCP repair grader
cargo run -q -p makey-cli -- --project-root . bench
python3 -B -m unittest discover -s scripts -p test_run_agent_bench.py
python3 scripts/run_agent_bench.py --smoke-test --makey-bin target/debug/makey --repo-root .

# Aggregate saved JSON scorecards offline across Tier 1 and Tier 2 tracks
python3 scripts/run_agent_bench.py --compare run_local.json run_controls.json \
  --out-json compare.json --out-md compare.md

# Local OpenAI-compatible server (localhost only, $0)
python3 scripts/run_agent_bench.py --makey-bin target/debug/makey --repo-root . \
  --endpoint http://127.0.0.1:11434/v1/chat/completions --model qwen3.8:27b --max-turns 10 \
  --out-json out-bench.json --out-md out-bench.md
```
