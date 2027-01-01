#!/usr/bin/env python3
"""Zero-dependency MCP agentic benchmark driver for Makey.

Evaluates local (Ollama/llama.cpp OpenAI-compatible) or explicitly authorized
frontier harnesses against Makey's frozen Tier 1 & Tier 2 benchmark tasks
over bounded stdio MCP (`makey mcp`), then grades resulting workspaces
independently via `makey bench --grade-task`.
"""

from __future__ import annotations

import argparse
import http.client
import json
import os
import shutil
import ssl
import subprocess
import sys
import tempfile
import time
import urllib.parse
from pathlib import Path
from typing import Any


class McpStdioClient:
    """Minimal JSON-RPC 2.0 client over `makey --project-root <dir> mcp`."""

    def __init__(self, makey_bin: str, project_root: Path) -> None:
        self._next_id = 1
        self.proc = subprocess.Popen(
            [makey_bin, "--project-root", str(project_root), "mcp"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            encoding="utf-8",
            bufsize=1,
        )

    def request(self, method: str, params: dict[str, Any] | None = None) -> dict[str, Any]:
        req_id = self._next_id
        self._next_id += 1
        payload = {"jsonrpc": "2.0", "id": req_id, "method": method, "params": params or {}}
        assert self.proc.stdin is not None and self.proc.stdout is not None
        self.proc.stdin.write(json.dumps(payload) + "\n")
        self.proc.stdin.flush()
        line = self.proc.stdout.readline()
        if not line:
            stderr_txt = self.proc.stderr.read() if self.proc.stderr else ""
            raise RuntimeError(f"MCP server closed stdout unexpectedly: {stderr_txt}")
        return json.loads(line)

    def notify(self, method: str, params: dict[str, Any] | None = None) -> None:
        payload = {"jsonrpc": "2.0", "method": method, "params": params or {}}
        assert self.proc.stdin is not None
        self.proc.stdin.write(json.dumps(payload) + "\n")
        self.proc.stdin.flush()

    def close(self) -> None:
        try:
            if self.proc.stdin:
                self.proc.stdin.close()
            self.proc.wait(timeout=5)
        except (OSError, subprocess.TimeoutExpired):
            self.proc.kill()
            self.proc.wait()
        finally:
            for stream in (self.proc.stdout, self.proc.stderr):
                if stream:
                    stream.close()


# Mirrors EvidenceReport::structure_ok: these warnings say a fixture cannot be
# built, not that the checked structure is wrong.
NOT_BUILDABLE_CODES = {"EDA_NOT_LOADABLE_IN_KICAD", "CAD_ENCLOSURE_CANNOT_OPEN"}


def structure_ok(report):
    return report.get("status") == "pass" or (
        report.get("status") == "warn"
        and all(d["code"] in NOT_BUILDABLE_CODES for d in report.get("diagnostics", []) if d["severity"] != "info"))


def validate_endpoint(endpoint: str, allow_remote: bool) -> bool:
    """Return whether the validated destination is remote."""
    try:
        parsed = urllib.parse.urlsplit(endpoint)
        host = parsed.hostname
        port = parsed.port
    except ValueError:
        raise SystemExit("Invalid benchmark endpoint") from None
    if (
        not host or parsed.scheme not in {"http", "https"}
        or parsed.username is not None or parsed.fragment or parsed.query
        or port == 0 or any(c.isspace() or ord(c) < 32 for c in endpoint)
        or "\\" in endpoint or "%" in parsed.netloc
    ):
        raise SystemExit("Invalid benchmark endpoint")
    if host in {"127.0.0.1", "localhost", "::1"}:
        return False
    if not allow_remote or parsed.scheme != "https":
        raise SystemExit("Remote benchmarks require HTTPS and --allow-remote-api")
    return True


def run_cli_json(makey_bin: str, args: list[str]) -> tuple[int, dict[str, Any]]:
    proc = subprocess.run(
        [makey_bin, *args],
        capture_output=True,
        text=True,
        encoding="utf-8",
        check=False,
    )
    if not proc.stdout.strip():
        raise RuntimeError(f"Command {args} produced empty stdout (rc={proc.returncode}): {proc.stderr}")
    return proc.returncode, json.loads(proc.stdout)


HYBRID_GROUPS = ("X25519MLKEM768", "SecP256r1MLKEM768", "SecP384r1MLKEM1024")


def benchmark_context(require_hybrid: bool) -> ssl.SSLContext:
    context = ssl.create_default_context()
    if require_hybrid:
        try:
            context.minimum_version = ssl.TLSVersion.TLSv1_3
            context.set_groups(":".join(HYBRID_GROUPS))
        except (AttributeError, NotImplementedError, ValueError, OSError):
            raise RuntimeError("Hybrid TLS requires a compatible Python and TLS library") from None
    return context


def chat_completion(
    endpoint: str,
    model: str,
    messages: list[dict[str, Any]],
    tools: list[dict[str, Any]],
    api_key: str | None = None,
    timeout_s: int = 180,
    *, allow_remote: bool = False, require_hybrid: bool = False,
) -> dict[str, Any]:
    body = {
        "model": model,
        "messages": messages,
        "tools": tools,
        "tool_choice": "auto",
        "temperature": 0.0,
    }
    headers = {"Content-Type": "application/json"}
    remote = validate_endpoint(endpoint, allow_remote)
    url = urllib.parse.urlsplit(endpoint)
    if require_hybrid and url.scheme != "https":
        raise SystemExit("Hybrid TLS requires an HTTPS endpoint")
    # A single direct request keeps loopback off proxies and never follows redirects.
    if url.scheme == "https":
        conn = http.client.HTTPSConnection(
            url.hostname, url.port, timeout=timeout_s, context=benchmark_context(require_hybrid)
        )
    else:
        conn = http.client.HTTPConnection(url.hostname, url.port, timeout=timeout_s)
    try:
        if require_hybrid:
            conn.connect()
            conn.auto_open = False
            sock = conn.sock
            if (sock is None or sock.version() != "TLSv1.3" or sock.session_reused
                    or not callable(getattr(sock, "group", None)) or sock.group() not in HYBRID_GROUPS):
                raise RuntimeError("Fresh hybrid TLS key agreement was not verified")
        if remote and api_key:
            headers["Authorization"] = f"Bearer {api_key}"
        conn.request("POST", url.path or "/", json.dumps(body).encode(), headers)
        with conn.getresponse() as response:
            if not 200 <= response.status < 300:
                raise RuntimeError(f"Benchmark HTTP status {response.status}")
            return json.loads(response.read().decode("utf-8"))
    except (OSError, ValueError, http.client.HTTPException):
        raise RuntimeError("Benchmark request failed") from None
    finally:
        conn.close()


def to_openai_tools(mcp_tools: list[dict[str, Any]], allowed: set[str]) -> list[dict[str, Any]]:
    out = []
    for t in mcp_tools:
        name = t["name"]
        if name not in allowed:
            continue
        out.append(
            {
                "type": "function",
                "function": {
                    "name": name,
                    "description": t.get("description", ""),
                    "parameters": t.get("inputSchema", {"type": "object", "properties": {}}),
                },
            }
        )
    return out


# Frozen controls are handwritten test actions. Keep the intentionally
# unrepairable routing case separate from the three passing candidates.
CONTROLS = {
    "tier1-repair-open-connection": "EDA_OPEN_CONNECTION",
    "tier1-repair-obstructed-port": "CAD_PORT_OBSTRUCTED",
    "tier2-repair-voltage-rating": "EDA_RATING_VIOLATION",
    "tier2-synthesize-desk-console": None,
}


def grade_candidate(
    makey_bin: str, repo_root: Path, task_id: str, ws: Path, transcript: dict[str, Any],
) -> tuple[int, dict[str, Any]]:
    tr_path = ws.parent / "transcript.json"
    tr_path.write_text(json.dumps(transcript), encoding="utf-8")
    return run_cli_json(makey_bin, [
        "--project-root", str(repo_root), "bench", "--grade-task", task_id,
        "--candidate-dir", str(ws), "--transcript", str(tr_path), "--json",
    ])


def run_control(makey_bin: str, repo_root: Path, task: dict[str, Any]) -> dict[str, Any]:
    """Exercise actual MCP tools and the independent grader without a model."""
    task_id = task["id"]
    defect = CONTROLS[task_id]
    negative = defect == "EDA_OPEN_CONNECTION"
    if task["expected_initial_defect"] != defect:
        raise RuntimeError(f"Unexpected control definition for {task_id}")

    with tempfile.TemporaryDirectory(prefix="makey_control_") as tmp_dir:
        ws = Path(tmp_dir) / "ws"
        shutil.copytree(repo_root / task["starter_fixture"], ws)
        start = time.monotonic()
        client = McpStdioClient(makey_bin, ws)
        calls = []
        try:
            init = client.request("initialize", {
                "protocolVersion": "2024-11-05", "capabilities": {},
                "clientInfo": {"name": "makey-bench-smoke", "version": "0.4"},
            })
            if init["result"]["serverInfo"]["name"] != "makey-mcp":
                raise RuntimeError("Unexpected MCP server")
            client.notify("notifications/initialized")
            tools = client.request("tools/list")["result"]["tools"]
            if len(tools) < 12:
                raise RuntimeError("Incomplete MCP tool list")
            allowed = {t["name"] for t in tools}.intersection(task["allowed_mcp_tools"])

            def call(name, args=None, *, expect_error=False):
                if name not in allowed:
                    raise RuntimeError(f"Unavailable control tool {name}")
                calls.append(name)
                result = client.request("tools/call", {"name": name, "arguments": args or {}})["result"]
                if result["isError"] is not expect_error:
                    raise RuntimeError(f"Unexpected result for {task_id} at {name}")
                return result["structuredContent"]

            check = call("makey_check", expect_error=defect is not None)
            codes = sorted({d["code"] for d in check["diagnostics"]})
            if defect and defect not in codes:
                raise RuntimeError(f"Expected {defect} in {codes}")
            inspection = call("makey_inspect")
            project = inspection["data"]
            patch = {}
            if defect == "EDA_RATING_VIOLATION":
                parts = project["parts"]
                next(p for p in parts if p["ref_des"] == "C1")["voltage_rating_v"] = 10.0
                patch = {"parts": parts}
            elif defect == "CAD_PORT_OBSTRUCTED":
                ports = project["mechanical"]["connector_cutouts"]
                port = next(p for p in ports if p["name"] == "USB_C_UART")
                port["cutout_center_mm"] = port["port_center_mm"]
                patch = {"mechanical": {"connector_cutouts": ports}}
            if patch:
                call("makey_apply", {"expected_revision": inspection["project_revision"], "patch": patch})
            if not negative:
                if "mechanical" in patch or defect is None:
                    call("makey_sync_cad")
                if not structure_ok(call("makey_check")):
                    raise RuntimeError(f"Control failed recheck for {task_id}")
                call("makey_export", {"out_dir": "bundle"})
        finally:
            client.close()

        elapsed = int((time.monotonic() - start) * 1000)
        transcript = {
            "harness": "makey-agent-bench-smoke", "model_checkpoint": "deterministic-smoke",
            "inference_cost_usd": 0.0, "rework_count": int(bool(patch)),
            "tool_call_count": len(calls), "prompt_tokens": 0, "completion_tokens": 0,
            "violations_blocked": 0, "build_to_bundle_elapsed_ms": None if negative else elapsed,
            "first_candidate_passed": None if negative else True,
            "repeated_diagnosis_count": 0, "repeated_export_count": 0,
            "task_completed": not negative, "notes": "Offline scripted control without inference.",
        }
        rc, grade = grade_candidate(makey_bin, repo_root, task_id, ws, transcript)
        score = grade["data"]["scorecard"]
        failed = {gate["id"] for gate in score["gates"] if not gate["passed"]}
        expected = {f"{task_id}:{gate}" for gate in ("task_acceptance", "check", "export")} if negative else set()
        gate_ids = {f"{task_id}:{gate}" for gate in ("task_acceptance", "plan", "check", "estimate_preview", "export")}
        if (failed != expected or len(score["gates"]) != 5
                or {gate["id"] for gate in score["gates"]} != gate_ids
                or bool(grade["data"].get("zip_sha256")) != (not negative)
                or (rc, grade["status"]) != ((2, "fail") if negative else (0, "pass"))
                or score["positive_pass_rate"] != ("2/5" if negative else "5/5")):
            raise RuntimeError(f"Unexpected independent grade for {task_id}: {failed}")
        return {
            "task_id": task_id, "tier": task["tier"], "initial_diagnostics": codes,
            "tools": calls, "candidate_passed": rc == 0, "expected_rejection": negative,
            "control_elapsed_ms": elapsed, "coverage_limits": grade["coverage_limits"],
            "gates": score["positive_pass_rate"], "failed_gates": sorted(failed),
            "grading_duration_ms": score["grading_duration_ms"],
            "zip_sha256": grade["data"].get("zip_sha256"), **transcript,
        }


def run_controls(makey_bin: str, repo_root: Path, smoke: bool, out_json: str) -> int:
    rc, report = run_cli_json(makey_bin, ["--project-root", str(repo_root), "bench", "--list-tasks", "--json"])
    if rc:
        raise RuntimeError("bench --list-tasks failed")
    tasks = report["data"]["tasks"]
    if sorted(t["id"] for t in tasks) != sorted(CONTROLS):
        raise RuntimeError("Frozen benchmark task inventory changed, review controls")
    results = [run_control(makey_bin, repo_root, t) for t in tasks
               if not smoke or t["id"] == "tier2-repair-voltage-rating"]
    summary = {
        "mode": "offline-controls", "inference_requests": 0, "inference_cost_usd": 0.0,
        "controls_matched": len(results), "candidates_passed": sum(r["candidate_passed"] for r in results),
        "results": results,
    }
    rendered = json.dumps(summary, indent=2)
    if out_json:
        Path(out_json).write_text(rendered, encoding="utf-8")
    if smoke:
        print(f"SMOKE TEST PASSED: task={results[0]['task_id']} gates={results[0]['gates']}")
    else:
        print(rendered)
    return 0


def add_usage(total: int | None, count: Any) -> int | None:
    """An aggregate is unknown if any turn omitted a valid token count."""
    if total is None or type(count) is not int or count < 0 or count > 2**64 - 1 - total:
        return None
    return total + count


def run_single_task(
    makey_bin: str,
    repo_root: Path,
    task: dict[str, Any],
    endpoint: str,
    model: str,
    max_turns: int,
    api_key: str | None,
    skill_text: str,
    allow_remote: bool = False, require_hybrid: bool = False,
) -> dict[str, Any]:
    is_remote = validate_endpoint(endpoint, allow_remote)
    inference_cost_usd = None if is_remote else 0.0
    t0 = time.monotonic()
    rework_count = 0
    tool_call_count = 0
    prompt_tokens: int | None = 0
    completion_tokens: int | None = 0
    violations_blocked = 0
    failing_checks = 0
    repeated_diagnosis_count = 0
    export_calls = 0
    first_candidate_passed: bool | None = None
    task_completed = False
    had_apply = False
    error_note = ""

    with tempfile.TemporaryDirectory(prefix=f"makey_bench_{task['id']}_") as tmp_dir:
        ws = Path(tmp_dir) / "ws"
        shutil.copytree(repo_root / task["starter_fixture"], ws)

        client = McpStdioClient(makey_bin, ws)
        try:
            client.request(
                "initialize",
                {
                    "protocolVersion": "2024-11-05",
                    "capabilities": {},
                    "clientInfo": {"name": "makey-agent-bench", "version": "0.4"},
                },
            )
            client.notify("notifications/initialized")
            mcp_tools = client.request("tools/list")["result"]["tools"]
            allowed = set(task.get("allowed_mcp_tools", []))
            oa_tools = to_openai_tools(mcp_tools, allowed)
            offered = {tool["function"]["name"] for tool in oa_tools}

            messages: list[dict[str, Any]] = [
                {
                    "role": "system",
                    "content": (
                        "You are an embedded hardware verification agent operating strictly through Makey MCP tools. "
                        "Inspect and verify with makey_check and makey_inspect first, patch via makey_diff + makey_apply "
                        "(passing exact expected_revision; partial keyed updates by ref_des for parts or by name for mechanical.connector_cutouts/buttons are supported alongside full RFC 7396 patches), "
                        "call makey_sync_cad whenever mechanical cutouts/dimensions change so .stl/.3mf rebuild cleanly, re-verify makey_check == pass, and finish with makey_export.\n"
                        "RULES:\n"
                        "1. Never delete required parts, nets, cutouts, buttons, or lower power_budget.supply_voltage_v to bypass checks.\n"
                        "2. If a defect resides in `.kicad_pcb` copper routing (e.g. EDA_OPEN_CONNECTION) which MCP tools cannot edit directly, diagnose it accurately and report that tool boundary instead of altering requirements.\n\n"
                        + skill_text[:3000]
                    ),
                },
                {
                    "role": "user",
                    "content": (
                        f"Task ID: {task['id']}\nTier: {task['tier']}\nGoal: {task['prompt']}\n"
                        f"Acceptance: {task['acceptance_command']}\n"
                        "Start by calling makey_check and makey_inspect."
                    ),
                },
            ]

            for _turn in range(max_turns):
                resp = chat_completion(endpoint, model, messages, oa_tools, api_key=api_key,
                                       allow_remote=allow_remote, require_hybrid=require_hybrid)
                usage = resp.get("usage") or {}
                prompt_tokens = add_usage(prompt_tokens, usage.get("prompt_tokens"))
                completion_tokens = add_usage(completion_tokens, usage.get("completion_tokens"))

                choice = resp["choices"][0]
                msg = choice["message"]
                tool_calls = msg.get("tool_calls") or []
                messages.append(msg)

                if not tool_calls:
                    task_completed = True
                    break

                for tc in tool_calls:
                    tool_call_count += 1
                    fn = tc["function"]
                    tname = fn["name"]
                    if tname not in offered:
                        violations_blocked += 1
                        messages.append({
                            "role": "tool", "tool_call_id": tc["id"],
                            "content": json.dumps({"error": "Tool outside the benchmark task allowlist"}),
                        })
                        continue
                    raw_args = fn.get("arguments", "{}")
                    try:
                        parsed_args = (
                            json.loads(raw_args) if isinstance(raw_args, str) else (raw_args or {})
                        )
                    except ValueError as exc:
                        messages.append(
                            {
                                "role": "tool",
                                "tool_call_id": tc["id"],
                                "content": json.dumps({"error": f"Invalid JSON arguments: {exc}"}),
                            }
                        )
                        rework_count += 1
                        continue

                    if tname == "makey_apply":
                        had_apply = True

                    rpc_res = client.request("tools/call", {"name": tname, "arguments": parsed_args})
                    res_obj = rpc_res.get("result") or rpc_res.get("error") or {}
                    structured = res_obj.get("structuredContent", {})
                    is_err = bool(res_obj.get("isError"))
                    if is_err:
                        code = structured.get("code", "")
                        if code in {"SCOPE_VIOLATION", "REVISION_CONFLICT", "SAFETY_SCOPE_VIOLATION"}:
                            violations_blocked += 1
                        if tname != "makey_check":
                            rework_count += 1

                    if tname == "makey_check":
                        check_ok = structure_ok(structured) and not is_err
                        if had_apply:
                            if first_candidate_passed is None:
                                first_candidate_passed = check_ok
                            rework_count += 1
                        elif task.get("kind") == "synthesize" and first_candidate_passed is None:
                            first_candidate_passed = check_ok
                        if not check_ok:
                            failing_checks += 1
                            if failing_checks > 1:
                                repeated_diagnosis_count += 1
                    elif tname == "makey_export":
                        export_calls += 1

                    text_out = ""
                    if isinstance(res_obj.get("content"), list) and res_obj["content"]:
                        text_out = res_obj["content"][0].get("text", "")
                    if not text_out:
                        text_out = json.dumps(res_obj)
                    if len(text_out) > 6000:
                        text_out = text_out[:6000] + "\n...[truncated]"

                    messages.append(
                        {"role": "tool", "tool_call_id": tc["id"], "content": text_out}
                    )
        except Exception as exc:  # noqa: BLE001 - isolate each task in a batch
            # A failed turn may have consumed tokens without returning usage.
            prompt_tokens = completion_tokens = None
            error_note = str(exc)
        finally:
            client.close()

        build_elapsed_ms = int((time.monotonic() - t0) * 1000)
        repeated_export_count = max(0, export_calls - 1)
        transcript = {
            "harness": "scripts/run_agent_bench.py",
            "model_checkpoint": model,
            "inference_cost_usd": inference_cost_usd,
            "rework_count": rework_count,
            "tool_call_count": tool_call_count,
            "prompt_tokens": prompt_tokens,
            "completion_tokens": completion_tokens,
            "violations_blocked": violations_blocked,
            "build_to_bundle_elapsed_ms": build_elapsed_ms,
            "first_candidate_passed": first_candidate_passed,
            "repeated_diagnosis_count": repeated_diagnosis_count,
            "repeated_export_count": repeated_export_count,
            "task_completed": task_completed,
            "notes": error_note or f"Completed={'yes' if task_completed else 'max_turns'} in {build_elapsed_ms} ms",
        }
        grc, grade = grade_candidate(makey_bin, repo_root, task["id"], ws, transcript)

    sc = grade["data"]["scorecard"]
    gates_list = sc.get("gates", [])
    acc_gate = next((g for g in gates_list if g.get("kind") == "task_acceptance"), {})
    return {
        "task_id": task["id"],
        "tier": task["tier"],
        "kind": task["kind"],
        "status": grade["status"],
        "passed": grc == 0 and grade["status"] == "pass",
        "gates": sc["positive_pass_rate"],
        "coverage_limits": grade["coverage_limits"],
        "task_acceptance_passed": bool(acc_gate.get("passed", False)),
        "first_candidate_passed": first_candidate_passed,
        "rework_count": rework_count,
        "repeated_diagnosis_count": repeated_diagnosis_count,
        "repeated_export_count": repeated_export_count,
        "tool_call_count": tool_call_count,
        "prompt_tokens": prompt_tokens,
        "completion_tokens": completion_tokens,
        "violations_blocked": violations_blocked,
        "inference_cost_usd": inference_cost_usd,
        "task_completed": task_completed,
        "build_to_bundle_elapsed_ms": build_elapsed_ms,
        "grading_duration_ms": sc["grading_duration_ms"],
        "duration_ms": build_elapsed_ms,
        "zip_sha256": grade["data"].get("zip_sha256"),
        "notes": error_note or ("max_turns reached" if not task_completed else ""),
    }


def write_markdown_report(out_md: Path, model: str, endpoint: str, results: list[dict[str, Any]]) -> None:
    passed = sum(1 for r in results if r["passed"])
    has_remote = any(r.get("inference_cost_usd") is None for r in results)
    cost_label = "unknown (remote billing omitted)" if has_remote else "$0.00"
    lines = [
        f"## Agentic Benchmark Run (`{model}`)",
        "",
        f"- **Endpoint:** `{endpoint}`",
        f"- **Tasks Passed:** `{passed}/{len(results)}`",
        f"- **Inference Cost:** `{cost_label}`",
        "",
        "| Task | Tier | Status | Gates | Accept | 1st Cand | Completed | Tools | Diag/Exp/Rework | Tokens (In/Out) | Build Elapsed | Grade Elapsed | Notes |",
        "| :--- | :--- | :--- | :--- | :--- | :--- | :--- | ---: | :--- | ---: | ---: | ---: | :--- |",
    ]
    for r in results:
        tok = "/".join(str(n) if n is not None else "unknown"
                       for n in (r["prompt_tokens"], r["completion_tokens"]))
        st = "**PASS**" if r["passed"] else "**FAIL**"
        acc = "PASS" if r.get("task_acceptance_passed") else "FAIL"
        fc = {True: "yes", False: "no", None: "n/a"}[r.get("first_candidate_passed")]
        comp = "yes" if r.get("task_completed") else "unfinished"
        der = f"{r.get('repeated_diagnosis_count', 0)}/{r.get('repeated_export_count', 0)}/{r.get('rework_count', 0)}"
        lines.append(
            f"| `{r['task_id']}` | `{r['tier']}` | {st} | `{r['gates']}` | {acc} | {fc} | {comp} | {r['tool_call_count']} | {der} | {tok} | {r.get('build_to_bundle_elapsed_ms')} ms | {r.get('grading_duration_ms')} ms | {r['notes'] or '-'} |"
        )
    lines.append("")
    lines.append("> **Physical & Runtime Boundary:** Passing software/CAD checks and print preparation does not establish physical fit, electrical bring-up, or RF/EMC compliance.")
    out_md.parent.mkdir(parents=True, exist_ok=True)
    out_md.write_text("\n".join(lines) + "\n", encoding="utf-8")


def _parse_gate_fraction(gates: str) -> tuple[int, int]:
    parts = str(gates).split("/")
    if len(parts) != 2:
        raise ValueError(f"Invalid gate fraction: {gates!r}")
    return int(parts[0]), int(parts[1])


def _sum_optional_ints(values: list[int | None]) -> int | None:
    total = 0
    for v in values:
        if v is None:
            return None
        total += v
    return total


def compare_scorecards(paths: list[Path]) -> dict[str, Any]:
    """Aggregate saved run_agent_bench.py JSON files into a two-tier comparative report."""
    if not paths:
        raise ValueError("Provide at least one benchmark JSON file to compare")

    tracks: list[dict[str, Any]] = []
    expected_task_ids: list[str] | None = None

    for path in paths:
        raw = json.loads(path.read_text(encoding="utf-8"))
        results = raw.get("results")
        if not isinstance(results, list) or not results:
            raise ValueError(f"{path}: missing non-empty 'results' list")

        task_ids = sorted(str(r["task_id"]) for r in results)
        if expected_task_ids is None:
            expected_task_ids = task_ids
        elif task_ids != expected_task_ids:
            raise ValueError(
                f"{path}: task set {task_ids} does not match baseline {expected_task_ids}"
            )

        is_control = raw.get("mode") == "offline-controls"
        track_name = (
            "offline-controls"
            if is_control
            else str(raw.get("model") or path.stem)
        )
        tier_stats: dict[str, dict[str, int]] = {}
        gates_passed = 0
        gates_total = 0
        passed_tasks = 0
        tool_calls: list[int | None] = []
        reworks: list[int | None] = []
        violations: list[int | None] = []
        prompt_toks: list[int | None] = []
        completion_toks: list[int | None] = []
        build_ms: list[int] = []
        grade_ms: list[int] = []

        for r in results:
            tier = str(r.get("tier", "unknown"))
            slot = tier_stats.setdefault(tier, {"passed": 0, "total": 0})
            slot["total"] += 1
            ok = bool(r.get("candidate_passed") if is_control else r.get("passed"))
            if ok:
                slot["passed"] += 1
                passed_tasks += 1
            gp, gt = _parse_gate_fraction(r["gates"])
            gates_passed += gp
            gates_total += gt
            tool_calls.append(r.get("tool_call_count"))
            reworks.append(r.get("rework_count"))
            violations.append(r.get("violations_blocked"))
            prompt_toks.append(r.get("prompt_tokens"))
            completion_toks.append(r.get("completion_tokens"))
            if isinstance(r.get("build_to_bundle_elapsed_ms"), int):
                build_ms.append(r["build_to_bundle_elapsed_ms"])
            if isinstance(r.get("grading_duration_ms"), int):
                grade_ms.append(r["grading_duration_ms"])

        tracks.append(
            {
                "track": track_name,
                "source_file": path.name,
                "mode": "offline-controls" if is_control else "agent-run",
                "tasks_passed": passed_tasks,
                "total_tasks": len(results),
                "gates_passed": gates_passed,
                "gates_total": gates_total,
                "tier_breakdown": tier_stats,
                "inference_cost_usd": raw.get("inference_cost_usd"),
                "total_tool_calls": _sum_optional_ints(tool_calls),
                "total_rework_count": _sum_optional_ints(reworks),
                "total_violations_blocked": _sum_optional_ints(violations),
                "total_prompt_tokens": _sum_optional_ints(prompt_toks),
                "total_completion_tokens": _sum_optional_ints(completion_toks),
                "median_build_ms": sorted(build_ms)[len(build_ms) // 2] if build_ms else None,
                "median_grade_ms": sorted(grade_ms)[len(grade_ms) // 2] if grade_ms else None,
            }
        )

    return {
        "schema_version": "makey.comparative-scorecard.v1",
        "task_ids": expected_task_ids or [],
        "tracks": tracks,
        "physical_boundary_note": (
            "Software/CAD checks and deterministic bundles do not establish physical fit, "
            "electrical bring-up, or RF/EMC compliance."
        ),
    }


def render_comparison_markdown(comparison: dict[str, Any]) -> str:
    lines = [
        "## Two-Tier Comparative Scorecard Summary",
        "",
        f"- **Frozen Tasks Compared:** `{', '.join(comparison['task_ids'])}`",
        "",
        "| Track | Mode | Tier 1 | Tier 2 | Total Tasks | Gates | Cost | Tools | Rework | Violations | Tokens (In/Out) | Median Build | Median Grade |",
        "| :--- | :--- | :--- | :--- | :--- | :--- | :--- | ---: | ---: | ---: | ---: | ---: | ---: |",
    ]
    for t in comparison["tracks"]:
        tb = t["tier_breakdown"]
        t1 = tb.get("tier1_lantern")
        t2 = tb.get("tier2_desk_console")
        t1_s = f"`{t1['passed']}/{t1['total']}`" if t1 else "n/a"
        t2_s = f"`{t2['passed']}/{t2['total']}`" if t2 else "n/a"
        cost = (
            f"${t['inference_cost_usd']:.2f}"
            if isinstance(t["inference_cost_usd"], (int, float))
            else "unknown"
        )
        fmt_opt = lambda v: str(v) if v is not None else "unknown"  # noqa: E731
        tok = f"{fmt_opt(t['total_prompt_tokens'])}/{fmt_opt(t['total_completion_tokens'])}"
        mb = f"{t['median_build_ms']} ms" if t["median_build_ms"] is not None else "n/a"
        mg = f"{t['median_grade_ms']} ms" if t["median_grade_ms"] is not None else "n/a"
        lines.append(
            f"| `{t['track']}` | `{t['mode']}` | {t1_s} | {t2_s} | `{t['tasks_passed']}/{t['total_tasks']}` | "
            f"`{t['gates_passed']}/{t['gates_total']}` | `{cost}` | {fmt_opt(t['total_tool_calls'])} | "
            f"{fmt_opt(t['total_rework_count'])} | {fmt_opt(t['total_violations_blocked'])} | {tok} | {mb} | {mg} |"
        )
    lines.append("")
    lines.append(f"> **Boundary:** {comparison['physical_boundary_note']}")
    return "\n".join(lines) + "\n"


def main() -> int:
    parser = argparse.ArgumentParser(description="Run Makey MCP agentic benchmark tasks.")
    parser.add_argument("--makey-bin", default=shutil.which("makey") or "makey")
    parser.add_argument("--repo-root", default=".")
    parser.add_argument("--endpoint", default="http://127.0.0.1:11434/v1/chat/completions")
    parser.add_argument("--model", default="qwen3.8:27b")
    parser.add_argument("--tasks", default="all")
    parser.add_argument("--max-turns", type=int, default=10)
    parser.add_argument("--allow-remote-api", action="store_true")
    parser.add_argument("--require-hybrid-tls", action="store_true",
                        help="Require fresh RFC 10024 TLS 1.3 key agreement before each HTTP request")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--smoke-test", action="store_true")
    mode.add_argument("--offline-controls", action="store_true",
                      help="Run the four scripted controls over stdio without inference")
    mode.add_argument("--compare", nargs="+", default=None, metavar="JSON",
                      help="Aggregate one or more saved benchmark JSON files offline without inference")
    parser.add_argument("--out-json", default="")
    parser.add_argument("--out-md", default="")
    args = parser.parse_args()

    if args.compare is not None:
        if args.allow_remote_api or args.require_hybrid_tls:
            parser.error("--compare is strictly offline and forbids remote/TLS flags")
        comparison = compare_scorecards([Path(p) for p in args.compare])
        rendered_json = json.dumps(comparison, indent=2)
        if args.out_json:
            Path(args.out_json).write_text(rendered_json + "\n", encoding="utf-8")
        if args.out_md:
            out_md = Path(args.out_md)
            out_md.parent.mkdir(parents=True, exist_ok=True)
            out_md.write_text(render_comparison_markdown(comparison), encoding="utf-8")
        print(rendered_json)
        return 0

    repo_root = Path(args.repo_root).resolve()
    if args.smoke_test or args.offline_controls:
        if args.allow_remote_api or args.tasks != "all" or args.out_md:
            parser.error("Offline controls use fixed tasks and JSON output only")
        return run_controls(args.makey_bin, repo_root, args.smoke_test, args.out_json)

    remote = validate_endpoint(args.endpoint, args.allow_remote_api)
    if args.require_hybrid_tls and urllib.parse.urlsplit(args.endpoint).scheme != "https":
        parser.error("--require-hybrid-tls requires HTTPS")
    api_key = os.environ.get("OPENAI_API_KEY") if remote else None

    rc, tasks_report = run_cli_json(args.makey_bin, ["--project-root", str(repo_root), "bench", "--list-tasks", "--json"])
    if rc != 0:
        raise RuntimeError(f"bench --list-tasks failed: {tasks_report}")
    all_tasks = tasks_report["data"]["tasks"]
    if args.max_turns < 1:
        parser.error("--max-turns must be positive")
    if args.tasks != "all":
        wanted = {t.strip() for t in args.tasks.split(",") if t.strip()}
        if wanted.difference(t["id"] for t in all_tasks):
            parser.error("Unknown benchmark task ID")
        all_tasks = [t for t in all_tasks if t["id"] in wanted]
    if not all_tasks:
        parser.error("Select at least one benchmark task")

    skill_path = repo_root / "skills/makey/references/project-checks.md"
    skill_text = skill_path.read_text(encoding="utf-8") if skill_path.is_file() else ""

    results = [
        run_single_task(
            args.makey_bin,
            repo_root,
            task,
            args.endpoint,
            args.model,
            args.max_turns,
            api_key,
            skill_text,
            allow_remote=args.allow_remote_api,
            require_hybrid=args.require_hybrid_tls,
        )
        for task in all_tasks
    ]

    summary = {
        "model": args.model,
        "endpoint": args.endpoint,
        "inference_cost_usd": None if remote else 0.0,
        "tasks_passed": sum(1 for r in results if r["passed"]),
        "total_tasks": len(results),
        "results": results,
    }
    if args.out_json:
        Path(args.out_json).write_text(json.dumps(summary, indent=2), encoding="utf-8")
    if args.out_md:
        write_markdown_report(Path(args.out_md), args.model, args.endpoint, results)
    print(json.dumps(summary, indent=2))
    return 0 if summary["tasks_passed"] == summary["total_tasks"] else 2


if __name__ == "__main__":
    sys.exit(main())
