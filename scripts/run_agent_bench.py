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
        if allowed and name not in allowed:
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


def run_smoke_test(makey_bin: str, repo_root: Path) -> int:
    rc, tasks_report = run_cli_json(makey_bin, ["--project-root", str(repo_root), "bench", "--list-tasks", "--json"])
    if rc != 0:
        raise RuntimeError(f"bench --list-tasks failed: {tasks_report}")
    tasks = tasks_report["data"]["tasks"]
    target = next(t for t in tasks if t["id"] == "tier2-repair-voltage-rating")

    with tempfile.TemporaryDirectory(prefix="makey_bench_smoke_") as tmp_dir:
        ws = Path(tmp_dir) / "ws"
        shutil.copytree(repo_root / target["starter_fixture"], ws)

        t0 = time.monotonic()
        client = McpStdioClient(makey_bin, ws)
        try:
            init = client.request(
                "initialize",
                {
                    "protocolVersion": "2024-11-05",
                    "capabilities": {},
                    "clientInfo": {"name": "makey-bench-smoke", "version": "0.4"},
                },
            )
            assert init["result"]["serverInfo"]["name"] == "makey-mcp"
            client.notify("notifications/initialized")
            tools = client.request("tools/list")["result"]["tools"]
            assert len(tools) >= 12

            chk1 = client.request("tools/call", {"name": "makey_check", "arguments": {}})
            assert chk1["result"]["isError"] is True
            insp = client.request("tools/call", {"name": "makey_inspect", "arguments": {}})
            rev = insp["result"]["structuredContent"]["project_revision"]
            parts = insp["result"]["structuredContent"]["data"]["parts"]
            for p in parts:
                if p["ref_des"] == "C1":
                    p["voltage_rating_v"] = 10.0

            client.request(
                "tools/call",
                {"name": "makey_apply", "arguments": {"expected_revision": rev, "patch": {"parts": parts}}},
            )
            chk2 = client.request("tools/call", {"name": "makey_check", "arguments": {}})
            assert chk2["result"]["structuredContent"]["status"] == "pass"
            exp = client.request("tools/call", {"name": "makey_export", "arguments": {"out_dir": "bundle"}})
            assert exp["result"]["isError"] is False
        finally:
            client.close()

        build_elapsed_ms = int((time.monotonic() - t0) * 1000)
        tr_path = Path(tmp_dir) / "transcript.json"
        tr_path.write_text(
            json.dumps(
                {
                    "harness": "makey-agent-bench-smoke",
                    "model_checkpoint": "deterministic-smoke",
                    "inference_cost_usd": 0.0,
                    "rework_count": 1,
                    "tool_call_count": 5,
                    "prompt_tokens": 0,
                    "completion_tokens": 0,
                    "violations_blocked": 0,
                    "build_to_bundle_elapsed_ms": build_elapsed_ms,
                    "first_candidate_passed": True,
                    "repeated_diagnosis_count": 0,
                    "repeated_export_count": 0,
                    "task_completed": True,
                    "notes": "Zero-cost MCP driver smoke check.",
                }
            ),
            encoding="utf-8",
        )
        grc, grade = run_cli_json(
            makey_bin,
            [
                "--project-root",
                str(repo_root),
                "bench",
                "--grade-task",
                target["id"],
                "--candidate-dir",
                str(ws),
                "--transcript",
                str(tr_path),
                "--json",
            ],
        )
        if grc != 0 or grade["status"] != "pass":
            raise RuntimeError(f"Smoke grading failed: {grade}")
        assert grade["data"]["scorecard"]["positive_pass_rate"] == "5/5"
        print(f"SMOKE TEST PASSED: task={target['id']} gates={grade['data']['scorecard']['positive_pass_rate']}")
    return 0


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
    prompt_tokens = 0
    completion_tokens = 0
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

            messages: list[dict[str, Any]] = [
                {
                    "role": "system",
                    "content": (
                        "You are an embedded hardware verification agent operating strictly through Makey MCP tools. "
                        "Inspect and verify with makey_check and makey_inspect first, patch via makey_diff + makey_apply "
                        "(passing exact expected_revision; preserve all existing fields/items when patching arrays such as parts or mechanical.connector_cutouts), "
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
                prompt_tokens += int(usage.get("prompt_tokens", 0) or 0)
                completion_tokens += int(usage.get("completion_tokens", 0) or 0)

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
                        check_ok = (structured.get("status") == "pass") and not is_err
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
            error_note = str(exc)
        finally:
            client.close()

        build_elapsed_ms = int((time.monotonic() - t0) * 1000)
        repeated_export_count = max(0, export_calls - 1)
        tr_path = Path(tmp_dir) / "transcript.json"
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
        tr_path.write_text(json.dumps(transcript), encoding="utf-8")

        grc, grade = run_cli_json(
            makey_bin,
            [
                "--project-root",
                str(repo_root),
                "bench",
                "--grade-task",
                task["id"],
                "--candidate-dir",
                str(ws),
                "--transcript",
                str(tr_path),
                "--json",
            ],
        )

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
        f"## Local Agentic Benchmark Run (`{model}`)",
        "",
        f"- **Endpoint:** `{endpoint}`",
        f"- **Tasks Passed:** `{passed}/{len(results)}`",
        f"- **Inference Cost:** `{cost_label}`",
        "",
        "| Task | Tier | Status | Gates | Accept | 1st Cand | Completed | Tools | Diag/Exp/Rework | Tokens (In/Out) | Build Elapsed | Grade Elapsed | Notes |",
        "| :--- | :--- | :--- | :--- | :--- | :--- | :--- | ---: | :--- | ---: | ---: | ---: | :--- |",
    ]
    for r in results:
        tok = f"{r['prompt_tokens']}/{r['completion_tokens']}"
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
    parser.add_argument("--smoke-test", action="store_true")
    parser.add_argument("--out-json", default="")
    parser.add_argument("--out-md", default="")
    args = parser.parse_args()

    repo_root = Path(args.repo_root).resolve()
    if args.smoke_test:
        return run_smoke_test(args.makey_bin, repo_root)

    remote = validate_endpoint(args.endpoint, args.allow_remote_api)
    if args.require_hybrid_tls and urllib.parse.urlsplit(args.endpoint).scheme != "https":
        parser.error("--require-hybrid-tls requires HTTPS")
    api_key = os.environ.get("OPENAI_API_KEY") if remote else None

    rc, tasks_report = run_cli_json(args.makey_bin, ["--project-root", str(repo_root), "bench", "--list-tasks", "--json"])
    if rc != 0:
        raise RuntimeError(f"bench --list-tasks failed: {tasks_report}")
    all_tasks = tasks_report["data"]["tasks"]
    if args.tasks != "all":
        wanted = {t.strip() for t in args.tasks.split(",") if t.strip()}
        all_tasks = [t for t in all_tasks if t["id"] in wanted]

    skill_path = repo_root / "skills/makey/SKILL.md"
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
