use makey_core::bench::{AgentRunTranscript, frozen_benchmark_tasks, grade_agent_workspace};
use makey_core::sandbox::ProjectSandbox;
use makey_core::schema::CheckStatus;
use makey_core::temp::ScopedTempDir;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn copy_dir_all(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for entry in std::fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let ty = entry.file_type().unwrap();
        if ty.is_dir() {
            copy_dir_all(&entry.path(), &dst.join(entry.file_name()));
        } else {
            std::fs::copy(entry.path(), dst.join(entry.file_name())).unwrap();
        }
    }
}

fn send_rpc(
    stdin: &mut impl Write,
    stdout: &mut BufReader<impl std::io::Read>,
    req: &Value,
) -> Value {
    writeln!(stdin, "{}", serde_json::to_string(req).unwrap()).unwrap();
    stdin.flush().unwrap();
    let mut line = String::new();
    stdout.read_line(&mut line).unwrap();
    serde_json::from_str(&line).unwrap()
}

#[test]
fn interactive_mcp_repair_loop_passes_agentic_benchmark_grader() {
    let tasks = frozen_benchmark_tasks();
    let task = tasks
        .iter()
        .find(|t| t.id == "tier2-repair-voltage-rating")
        .unwrap();

    let tmp = ScopedTempDir::new("makey_wave8_agentic").unwrap();
    let ws = tmp.path().join("candidate");
    copy_dir_all(&repo_root().join(&task.starter_fixture), &ws);

    let bin = env!("CARGO_BIN_EXE_makey");
    let mut child = Command::new(bin)
        .args(["--project-root", ws.to_str().unwrap(), "mcp"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();

    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());

    let _ = send_rpc(
        &mut stdin,
        &mut stdout,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": { "protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": { "name": "bench-driver", "version": "0.2" } }
        }),
    );

    // Step 1: Agent checks initial workspace and observes EDA_RATING_VIOLATION
    let check_initial = send_rpc(
        &mut stdin,
        &mut stdout,
        &json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "makey_check", "arguments": {}}}),
    );
    assert_eq!(check_initial["result"]["isError"], true);
    let diags = check_initial["result"]["structuredContent"]["diagnostics"]
        .as_array()
        .unwrap();
    assert!(diags.iter().any(|d| d["code"] == "EDA_RATING_VIOLATION"));

    // Step 2: Agent inspects manifest to locate revision and C1
    let inspect_resp = send_rpc(
        &mut stdin,
        &mut stdout,
        &json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "makey_inspect", "arguments": {}}}),
    );
    let rev = inspect_resp["result"]["structuredContent"]["project_revision"]
        .as_u64()
        .unwrap();
    let mut parts = inspect_resp["result"]["structuredContent"]["data"]["parts"]
        .as_array()
        .unwrap()
        .clone();
    for p in &mut parts {
        if p["ref_des"] == "C1" {
            p["voltage_rating_v"] = json!(10.0);
        }
    }

    // Step 3: Agent previews diff, then applies with expected_revision
    let patch = json!({ "parts": parts });
    let diff_resp = send_rpc(
        &mut stdin,
        &mut stdout,
        &json!({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "makey_diff", "arguments": {"patch": patch}}}),
    );
    assert_eq!(diff_resp["result"]["isError"], false);

    let apply_resp = send_rpc(
        &mut stdin,
        &mut stdout,
        &json!({"jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": {"name": "makey_apply", "arguments": {"expected_revision": rev, "patch": patch}}}),
    );
    assert_eq!(apply_resp["result"]["isError"], false);

    // Step 4: Agent re-checks and exports deterministic bundle
    let check_fixed = send_rpc(
        &mut stdin,
        &mut stdout,
        &json!({"jsonrpc": "2.0", "id": 6, "method": "tools/call", "params": {"name": "makey_check", "arguments": {}}}),
    );
    assert_eq!(check_fixed["result"]["isError"], false);
    assert_eq!(check_fixed["result"]["structuredContent"]["status"], "pass");

    let export_resp = send_rpc(
        &mut stdin,
        &mut stdout,
        &json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {"name": "makey_export", "arguments": {"out_dir": "bundle"}}}),
    );
    assert_eq!(export_resp["result"]["isError"], false);

    drop(stdin);
    let status = child.wait().unwrap();
    assert!(status.success());

    // Step 5: Grade the repaired workspace with real transcript metrics
    let repo_sb = ProjectSandbox::new(&repo_root()).unwrap();
    let transcript = AgentRunTranscript {
        harness: "scripted-mcp-repair-test".to_string(),
        model_checkpoint: "deterministic-repair-policy".to_string(),
        inference_cost_usd: 0.0,
        rework_count: 1,
        tool_call_count: 6,
        prompt_tokens: 0,
        completion_tokens: 0,
        violations_blocked: 0,
        notes: "Detected EDA_RATING_VIOLATION on C1 and patched voltage_rating_v to 10.0V via diff/apply."
            .to_string(),
    };
    let grade = grade_agent_workspace(&repo_sb, &task.id, &ws, Some(&transcript)).unwrap();
    assert_eq!(grade.status, CheckStatus::Pass, "{:?}", grade.diagnostics);
    assert_eq!(grade.data["scorecard"]["rework_count"], 1);
    assert_eq!(grade.data["scorecard"]["tool_call_count"], 6);
    assert_eq!(grade.data["scorecard"]["positive_pass_rate"], "4/4");
}
