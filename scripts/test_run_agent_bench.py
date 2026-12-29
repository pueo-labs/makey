import ssl
import unittest
from unittest.mock import patch

from run_agent_bench import chat_completion


class BenchmarkTransport(unittest.TestCase):
    @patch("http.client.HTTPSConnection")
    @patch("http.client.HTTPConnection")
    def test_refused_before_connect(self, plain, tls):
        for endpoint, opt_in in [
            ("http://example.invalid", True),
            ("https://example.invalid", False),
            ("file:///tmp/model", True),
            ("https://dummy@example.invalid", True),
            ("https://example.invalid:bad", True),
            ("https://example.invalid/?key=dummy", True),
        ]:
            with self.subTest(endpoint=endpoint), self.assertRaises(SystemExit) as err:
                chat_completion(endpoint, "model", [], [], "dummy", allow_remote=opt_in)
            self.assertNotIn("dummy", str(err.exception))
        plain.assert_not_called()
        tls.assert_not_called()

    @patch("http.client.HTTPConnection")
    def test_loopback_without_credentials(self, plain):
        response = plain.return_value.getresponse.return_value.__enter__.return_value
        response.status = 200
        response.read.return_value = b"{}"
        for host in ["localhost", "127.0.0.1", "[::1]"]:
            chat_completion(f"http://{host}:11434/v1", "model", [], [], "dummy", allow_remote=True)
            self.assertNotIn("Authorization", plain.return_value.request.call_args.args[3])

    @patch("http.client.HTTPSConnection")
    def test_verified_remote(self, tls):
        response = tls.return_value.getresponse.return_value.__enter__.return_value
        response.status = 200
        response.read.return_value = b'{"ok":true}'
        result = chat_completion("https://example.invalid/v1", "m", [], [], "dummy", allow_remote=True)
        self.assertEqual(result, {"ok": True})
        context = tls.call_args.kwargs["context"]
        self.assertTrue(context.check_hostname)
        self.assertEqual(context.verify_mode, ssl.CERT_REQUIRED)
        self.assertEqual(tls.return_value.request.call_args.args[3]["Authorization"], "Bearer dummy")

    @patch("http.client.HTTPSConnection")
    def test_no_retry_or_error_body(self, tls):
        conn = tls.return_value
        response = conn.getresponse.return_value.__enter__.return_value
        for status in (301, 302, 303, 307, 308, 401, 500):
            response.status = status
            conn.reset_mock()
            with self.assertRaises(RuntimeError) as err:
                chat_completion("https://example.invalid", "m", [], [], "dummy", allow_remote=True)
            self.assertNotIn("dummy", str(err.exception))
            conn.request.assert_called_once()
            response.read.assert_not_called()
            conn.close.assert_called_once()

class BenchmarkControls(unittest.TestCase):
    def test_incomplete_usage_never_looks_free(self):
        from run_agent_bench import add_usage

        self.assertEqual(add_usage(4, 0), 4)
        self.assertEqual(add_usage(4, 7), 11)
        for count in [None, -1, True, 1.5, "0", 2**64 - 1]:
            self.assertIsNone(add_usage(4, count))
        self.assertIsNone(add_usage(None, 12))

    @patch("run_agent_bench.chat_completion")
    @patch("run_agent_bench.run_cli_json")
    def test_invalid_selection_stops_before_inference(self, cli, model):
        import contextlib
        import io

        from run_agent_bench import main

        cli.return_value = (0, {"data": {"tasks": [{"id": "known"}]}})
        for args in [
            ["--tasks", ", "], ["--tasks", "unknown"], ["--tasks", "known,wrong"],
            ["--max-turns", "0"], ["--offline-controls", "--allow-remote-api"],
            ["--offline-controls", "--smoke-test"],
        ]:
            with patch("sys.argv", ["bench", *args]), contextlib.redirect_stderr(io.StringIO()):
                with self.assertRaises(SystemExit) as stopped:
                    main()
                self.assertEqual(stopped.exception.code, 2)
        model.assert_not_called()

    @patch("run_agent_bench.chat_completion")
    @patch("run_agent_bench.grade_candidate")
    @patch("run_agent_bench.McpStdioClient")
    def test_unoffered_tools_never_reach_stdio(self, mcp, grade, model):
        import tempfile
        from pathlib import Path

        from run_agent_bench import run_single_task, to_openai_tools

        tool = {"name": "makey_inspect"}
        self.assertEqual(to_openai_tools([tool], set()), [])
        client = mcp.return_value
        client.request.side_effect = [{}, {"result": {"tools": [tool]}}]
        task = {"id": "mock", "kind": "repair", "tier": "1", "prompt": "inspect",
                "acceptance_command": "check", "allowed_mcp_tools": ["makey_check"],
                "starter_fixture": "starter"}
        model.side_effect = [
            {"choices": [{"message": {"tool_calls": [
                {"id": str(i), "function": {"name": name}}
                for i, name in enumerate(["makey_inspect", "makey_check"])
            ]}}], "usage": {"prompt_tokens": 5, "completion_tokens": 1}},
            {"choices": [{"message": {"content": "done"}}], "usage": {"completion_tokens": 2}},
        ]
        grade.return_value = (2, {"status": "fail", "coverage_limits": [], "data": {"scorecard": {
            "positive_pass_rate": "0/5", "grading_duration_ms": 1,
        }}})
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "starter").mkdir()
            result = run_single_task("unused", root, task, "http://localhost", "mock", 2, None, "")
        self.assertEqual(client.request.call_count, 2)  # initialization and inventory only
        self.assertEqual(result["violations_blocked"], 2)
        self.assertIsNone(result["prompt_tokens"])
        self.assertEqual(result["completion_tokens"], 3)

    @patch("run_agent_bench.chat_completion", side_effect=AssertionError("unexpected inference"))
    def test_all_controls_through_real_mcp_and_grader(self, model):
        import contextlib
        import io
        import json
        import os
        import tempfile
        from pathlib import Path

        from run_agent_bench import main

        binary = os.environ.get("MAKEY_TEST_BIN")
        if not binary:
            self.skipTest("Set MAKEY_TEST_BIN to a built Makey CLI")
        with tempfile.TemporaryDirectory() as directory:
            report = Path(directory) / "controls.json"
            argv = ["bench", "--makey-bin", binary, "--offline-controls", "--out-json", str(report)]
            with patch("sys.argv", argv), contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(main(), 0)
            summary = json.loads(report.read_text(encoding="utf-8"))
        model.assert_not_called()
        self.assertEqual(summary["controls_matched"], 4)
        self.assertEqual(summary["candidates_passed"], 3)
        self.assertEqual(summary["inference_requests"], 0)
        rows = {r["task_id"]: r for r in summary["results"]}
        copper = rows["tier1-repair-open-connection"]
        self.assertTrue(copper["expected_rejection"])
        self.assertFalse(copper["candidate_passed"])
        self.assertEqual(copper["tools"], ["makey_check", "makey_inspect"])
        self.assertIsNone(copper["zip_sha256"])
        self.assertIsNone(copper["build_to_bundle_elapsed_ms"])
        self.assertIsNotNone(copper["control_elapsed_ms"])
        self.assertTrue(copper["coverage_limits"])
        for key, code in [
            ("tier1-repair-obstructed-port", "CAD_PORT_OBSTRUCTED"),
            ("tier2-repair-voltage-rating", "EDA_RATING_VIOLATION"),
        ]:
            self.assertIn(code, rows[key]["initial_diagnostics"])
            self.assertEqual(rows[key]["rework_count"], 1)
            self.assertEqual(rows[key]["gates"], "5/5")
            self.assertEqual(len(rows[key]["zip_sha256"]), 64)
        self.assertEqual(rows["tier2-synthesize-desk-console"]["rework_count"], 0)


class BenchmarkIntegration(unittest.TestCase):
    def test_offline_candidate_and_reports(self):
        import json
        import os
        import tempfile
        from pathlib import Path

        from run_agent_bench import main

        binary = os.environ.get("MAKEY_TEST_BIN")
        if not binary:
            self.skipTest("Set MAKEY_TEST_BIN to a built Makey CLI")
        with tempfile.TemporaryDirectory() as directory:
            report = Path(directory) / "summary.json"
            markdown = report.with_suffix(".md")
            argv = [
                "bench", "--makey-bin", binary, "--tasks", "tier2-repair-voltage-rating",
                "--out-json", str(report), "--out-md", str(markdown),
            ]
            calls = [
                {"id": "1", "function": {"name": "makey_check", "arguments": "{"}},
                {"id": "2", "function": {"name": "makey_check", "arguments": "{}"}},
            ]
            replies = [
                {"choices": [{"message": {"tool_calls": calls}}]},
                {"choices": [{"message": {"content": "finished"}}]},
            ]
            with patch("sys.argv", argv), patch("run_agent_bench.chat_completion", side_effect=replies) as model:
                self.assertEqual(main(), 2)  # The unmodified starter cannot pass grading.
                self.assertIsNone(model.call_args.kwargs["api_key"])
                self.assertFalse(model.call_args.kwargs["allow_remote"])
            result = json.loads(report.read_text(encoding="utf-8"))["results"][0]
            self.assertFalse(result["passed"])
            self.assertIsNone(result["prompt_tokens"])
            self.assertIsNone(result["completion_tokens"])
            self.assertIn("unknown/unknown", markdown.read_text(encoding="utf-8"))
            self.assertEqual(result["tool_call_count"], 2)
            self.assertEqual(result["rework_count"], 1)
            self.assertIsNotNone(result["build_to_bundle_elapsed_ms"])
            self.assertIsNotNone(result["grading_duration_ms"])
            self.assertTrue(result["task_completed"])
            self.assertFalse(result["task_acceptance_passed"])
            self.assertIn(result["task_id"], markdown.read_text(encoding="utf-8"))

            report_remote = Path(directory) / "remote.json"
            argv_remote = [
                "bench", "--makey-bin", binary, "--endpoint", "https://example.invalid/v1/chat/completions",
                "--allow-remote-api", "--tasks", "tier2-repair-voltage-rating",
                "--out-json", str(report_remote),
            ]
            with patch("sys.argv", argv_remote), patch("run_agent_bench.chat_completion", side_effect=[{"choices": [{"message": {"content": "done"}}]}]):
                self.assertEqual(main(), 2)
            remote_summary = json.loads(report_remote.read_text(encoding="utf-8"))
            self.assertIsNone(remote_summary["inference_cost_usd"])
            self.assertIsNone(remote_summary["results"][0]["inference_cost_usd"])

    def test_partial_keyed_patch_repairs_tier2_via_mcp_and_compare_aggregates(self):
        import json
        import os
        import tempfile
        from pathlib import Path

        from run_agent_bench import compare_scorecards, main, render_comparison_markdown

        binary = os.environ.get("MAKEY_TEST_BIN")
        if not binary:
            self.skipTest("Set MAKEY_TEST_BIN to a built Makey CLI")

        with tempfile.TemporaryDirectory() as directory:
            out_local = Path(directory) / "local_partial.json"
            argv = [
                "bench",
                "--makey-bin",
                binary,
                "--tasks",
                "tier2-repair-voltage-rating",
                "--model",
                "mock-local-partial",
                "--out-json",
                str(out_local),
            ]
            # Simulated local model issuing ONLY a keyed partial update for C1.
            partial_patch = json.dumps(
                {
                    "expected_revision": 1,
                    "patch": {"parts": [{"ref_des": "C1", "voltage_rating_v": 16.0}]},
                }
            )
            replies = [
                {
                    "usage": {"prompt_tokens": 200, "completion_tokens": 40},
                    "choices": [
                        {
                            "message": {
                                "tool_calls": [
                                    {"id": "t1", "function": {"name": "makey_check", "arguments": "{}"}},
                                    {"id": "t2", "function": {"name": "makey_inspect", "arguments": "{}"}},
                                ]
                            }
                        }
                    ],
                },
                {
                    "usage": {"prompt_tokens": 350, "completion_tokens": 55},
                    "choices": [
                        {
                            "message": {
                                "tool_calls": [
                                    {"id": "t3", "function": {"name": "makey_apply", "arguments": partial_patch}},
                                    {"id": "t4", "function": {"name": "makey_check", "arguments": "{}"}},
                                    {"id": "t5", "function": {"name": "makey_export", "arguments": "{\"out_dir\":\"bundle\"}"}},
                                ]
                            }
                        }
                    ],
                },
                {
                    "usage": {"prompt_tokens": 400, "completion_tokens": 20},
                    "choices": [{"message": {"content": "Repaired C1 to 16V and exported bundle."}}],
                },
            ]
            with patch("sys.argv", argv), patch("run_agent_bench.chat_completion", side_effect=replies):
                self.assertEqual(main(), 0)

            local_data = json.loads(out_local.read_text(encoding="utf-8"))
            self.assertEqual(local_data["tasks_passed"], 1)
            row = local_data["results"][0]
            self.assertTrue(row["passed"])
            self.assertEqual(row["gates"], "5/5")
            self.assertEqual(row["rework_count"], 1)
            self.assertTrue(row["first_candidate_passed"])
            self.assertEqual(row["prompt_tokens"], 950)
            self.assertEqual(row["completion_tokens"], 115)
            self.assertEqual(len(row["zip_sha256"]), 64)

            # Build a second synthetic remote-track summary with unknown cost/tokens and verify --compare.
            out_remote = Path(directory) / "remote_mock.json"
            remote_data = {
                "model": "mock-frontier",
                "endpoint": "https://example.invalid/v1/chat/completions",
                "inference_cost_usd": None,
                "tasks_passed": 0,
                "total_tasks": 1,
                "results": [
                    {
                        **row,
                        "passed": False,
                        "gates": "2/5",
                        "inference_cost_usd": None,
                        "prompt_tokens": None,
                        "completion_tokens": None,
                    }
                ],
            }
            out_remote.write_text(json.dumps(remote_data), encoding="utf-8")

            cmp_json = Path(directory) / "compare.json"
            cmp_md = Path(directory) / "compare.md"
            cmp_argv = [
                "bench",
                "--compare",
                str(out_local),
                str(out_remote),
                "--out-json",
                str(cmp_json),
                "--out-md",
                str(cmp_md),
            ]
            with patch("sys.argv", cmp_argv):
                self.assertEqual(main(), 0)
            compared = json.loads(cmp_json.read_text(encoding="utf-8"))
            self.assertEqual(compared["schema_version"], "makey.comparative-scorecard.v1")
            self.assertEqual(len(compared["tracks"]), 2)
            self.assertEqual(compared["tracks"][0]["gates_passed"], 5)
            self.assertIsNone(compared["tracks"][1]["inference_cost_usd"])
            self.assertIsNone(compared["tracks"][1]["total_prompt_tokens"])
            md = render_comparison_markdown(compared)
            self.assertIn("mock-local-partial", md)
            self.assertIn("unknown/unknown", md)

            # Mismatched task sets fail closed.
            bad_file = Path(directory) / "bad_tasks.json"
            bad_file.write_text(
                json.dumps({"model": "bad", "results": [{**row, "task_id": "tier1-repair-obstructed-port"}]}),
                encoding="utf-8",
            )
            with self.assertRaises(ValueError):
                compare_scorecards([out_local, bad_file])

class HybridAdmission(unittest.TestCase):
    @patch("http.client.HTTPSConnection")
    @patch("ssl.create_default_context")
    def test_admission_on_request_socket(self, default, tls):
        conn = tls.return_value
        resp = conn.getresponse.return_value.__enter__.return_value
        resp.status = 200
        resp.read.return_value = b"{}"
        for group, version, reused in [
            ("X25519", "TLSv1.3", False), (None, "TLSv1.3", False),
            ("X25519MLKEM768", "TLSv1.2", False), ("X25519MLKEM768", "TLSv1.3", True),
            ("X25519MLKEM768", "TLSv1.3", False),
        ]:
            conn.reset_mock()
            conn.sock.version.return_value = version
            conn.sock.group.return_value = group
            conn.sock.session_reused = reused

            def send():
                return chat_completion("https://example.invalid", "m", [], [], "dummy",
                                       allow_remote=True, require_hybrid=True)

            if group == "X25519MLKEM768" and version == "TLSv1.3" and not reused:
                self.assertEqual(send(), {})
                self.assertEqual(conn.request.call_args.args[3]["Authorization"], "Bearer dummy")
                self.assertFalse(conn.auto_open)
            else:
                with self.assertRaises(RuntimeError):
                    send()
                conn.request.assert_not_called()
            conn.connect.assert_called_once()
            conn.close.assert_called_once()
        self.assertEqual(default.return_value.minimum_version, ssl.TLSVersion.TLSv1_3)

    @patch("http.client.HTTPSConnection")
    @patch("ssl.create_default_context", return_value=object())
    def test_unsupported(self, default, tls):
        with self.assertRaises(RuntimeError):
            chat_completion("https://localhost", "m", [], [], require_hybrid=True)
        tls.assert_not_called()
        with self.assertRaises(SystemExit):
            chat_completion("http://localhost", "m", [], [], require_hybrid=True)

    @unittest.skipUnless(hasattr(ssl.SSLContext, "set_groups"), "Requires Python 3.15")
    def test_loopback_handshakes(self):
        import shutil
        import socket
        import subprocess
        import tempfile
        from concurrent.futures import ThreadPoolExecutor
        from pathlib import Path

        from run_agent_bench import HYBRID_GROUPS

        openssl = shutil.which("openssl")
        if not openssl or not set(HYBRID_GROUPS) <= set(ssl.create_default_context().get_groups()):
            self.skipTest("Requires OpenSSL CLI and RFC 10024 support")
        with tempfile.TemporaryDirectory() as tmp:
            cert = str(Path(tmp) / "cert.pem")
            key = str(Path(tmp) / "key.pem")
            subprocess.run([openssl, "req", "-x509", "-newkey", "rsa:2048", "-nodes",
                            "-subj", "/CN=localhost", "-addext", "subjectAltName=IP:127.0.0.1",
                            "-days", "1", "-keyout", key, "-out", cert], check=True, capture_output=True)
            for group in (*HYBRID_GROUPS, "X25519"):
                with self.subTest(group=group), socket.socket() as listener:
                    listener.bind(("127.0.0.1", 0))
                    listener.listen(1)
                    listener.settimeout(5)
                    server = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
                    server.load_cert_chain(cert, key)
                    server.set_groups(group)
                    client = ssl.create_default_context(cafile=cert)

                    def serve(server=server):
                        with listener.accept()[0] as peer:
                            peer.settimeout(5)
                            try:
                                with server.wrap_socket(peer, server_side=True) as stream:
                                    data = b""
                                    while b"\r\n\r\n" not in data:
                                        chunk = stream.recv(4096)
                                        if not chunk:
                                            return None
                                        data += chunk
                                    headers, body = data.split(b"\r\n\r\n", 1)
                                    size = int(headers.split(b"Content-Length: ")[1].splitlines()[0])
                                    while len(body) < size:
                                        chunk = stream.recv(4096)
                                        if not chunk:
                                            return None
                                        body += chunk
                                    stream.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}")
                                    return stream.group(), headers
                            except ssl.SSLError:
                                return None

                    url = "https://127.0.0.1:" + str(listener.getsockname()[1])
                    with ThreadPoolExecutor(1) as pool, patch("ssl.create_default_context", return_value=client):
                        result = pool.submit(serve)
                        if group == "X25519":
                            with self.assertRaises(RuntimeError):
                                chat_completion(url, "m", [], [], timeout_s=5, require_hybrid=True)
                            self.assertIsNone(result.result())
                        else:
                            self.assertEqual(chat_completion(url, "m", [], [], "dummy",
                                                             timeout_s=5, require_hybrid=True), {})
                            selected, headers = result.result()
                            self.assertEqual(selected, group)
                            self.assertNotIn(b"Authorization", headers)
