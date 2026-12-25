# Makey Comparative Benchmark Scorecard (Issue #5)

This scorecard pairs with [baseline-scorecard.md](baseline-scorecard.md) and compares execution tracks across identical frozen requirements, acceptance gates, and `$0` default safety constraints.

| Harness / Track | Scope Exercised | Acceptance Gates | Cost / External Dispatch | Verification Status |
| :--- | :--- | :--- | :--- | :--- |
| **`makey-deterministic-cli`** (`baseline-scorecard.md`) | Tier 1 Fleet Lantern + Tier 2 Modular Desk Console + Photo-to-CAD Reconstruction (`makey bench`) | **`13/13` PASS** (`5/5` positive, `8/8` injected defects caught; ZIP SHA-256 `eaf87c3fe366cf7037fa2a5b9611f24730f145cb199bd8bf1056faa5397d7b51`) | `$0.00` (offline Rust core; `print_dispatched=false`, `is_live_quote=false`) | Verified on every `cargo test` & `verify` CI run |
| **`scripts/run_agent_bench.py --smoke-test`** (`tier2-repair-voltage-rating`) | Scripted stdio MCP JSON-RPC repair loop (`makey_inspect` -> `makey_check` -> `makey_apply` -> `makey_check`) + independent workspace grader (`makey bench --grade-task`) | **`4/4` PASS** (repaired `R2` `16.0V -> 6.3V` failure; re-verified `Check=Pass`) | `$0.00` (local stdio MCP only; zero shell/purchase/print tools) | Verified locally & in `ubuntu-latest` CI `verify` job |
| **External Local Slicer CLI** (`C:\Program Files\Bambu Studio\bambu-studio.exe`) | Live headless 3MF slicing on `fixtures/fleet-lantern/custom-carrier/cad/enclosure.3mf` via `makey preview --json` | **PASS** (`slicer_backend="bambu-studio-cli"`, `estimated_print_minutes=77`, `wall_loops=2`, `infill_percent=20`, `estimated_layers=130`, `estimated_filament_grams=21.04`, captured `Info` `SLICER_PRINTABILITY_WARNING` cantilever notice) | `$0.00` (local CLI process in `ScopedTempDir`; `print_dispatched=false`) | Verified live on Windows evaluation host |
| **External Linux CAD CI** (`openscad` + `freecadcmd`) | Real `openscad` CSG STL compiles (`custom-carrier`, `tier2-desk-console`, reconstructed `part.scad`) and real `FreeCADCmd` NURBS `enclosure.step` / `part.step` exports | **Verified in `external-cad-tools` CI job** (`ISO-10303-21` STEP bundled in deterministic ZIP & `out/part.step`) | `$0.00` (GitHub-hosted `ubuntu-latest` runner; APT packages only) | Executed automatically in [.github/workflows/ci.yml](../../.github/workflows/ci.yml) |
| **Local Open-Weight Checkpoint** (`Qwen4-35B-A3B` GGUF via local `llama-server`, or Ollama `qwen3.8:27b` / `gemma4:26b`) | Autonomous MCP tool-calling repair without scripted hints | Pending (`—`) | `$0.00` (localhost-only enforced unless `--allow-remote-api` passed) | Deferred while host GPU is busy |
| **Frontier Model Harness** (explicit user authorization required) | Autonomous MCP tool-calling comparative run on Tier 1 / Tier 2 tasks | Pending (`—`) | Metered API (blocked by default unless user explicitly authorizes `--allow-remote-api`) | Awaiting explicit authorization |

## Reproducing Locally or Against a Local Model

```bash
# Deterministic offline suite + smoke MCP repair grader
cargo run -q -p makey-cli -- --project-root . bench
python3 scripts/run_agent_bench.py --smoke-test --makey-bin target/debug/makey --repo-root .

# Local OpenAI-compatible server (e.g., llama-server with Qwen4-35B-A3B or Ollama qwen3.8:27b / gemma4:26b, $0)
python3 scripts/run_agent_bench.py --makey-bin target/debug/makey --repo-root . \
  --endpoint http://127.0.0.1:11434/v1/chat/completions --model qwen3.8:27b --max-turns 8 \
  --out-json out-bench.json --out-md out-bench.md
```
