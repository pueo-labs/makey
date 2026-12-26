use makey_core::bench::{AgentRunTranscript, frozen_benchmark_tasks, grade_agent_workspace};
use makey_core::cad::sync_enclosure_report;
use makey_core::check::run_check;
use makey_core::ledger::{apply_patch, load_manifest};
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

fn starter_for_task(task_id: &str) -> PathBuf {
    let tasks = frozen_benchmark_tasks();
    let task = tasks.iter().find(|t| t.id == task_id).unwrap();
    repo_root().join(&task.starter_fixture)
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
            "params": { "protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": { "name": "bench-driver", "version": "0.4" } }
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

    // Step 5: Grade the repaired workspace with explicit transcript metrics
    let repo_sb = ProjectSandbox::new(&repo_root()).unwrap();
    let transcript = AgentRunTranscript {
        harness: "scripted-mcp-repair-test".to_string(),
        model_checkpoint: "deterministic-repair-policy".to_string(),
        inference_cost_usd: Some(0.0),
        rework_count: Some(1),
        tool_call_count: Some(6),
        prompt_tokens: Some(0),
        completion_tokens: Some(0),
        violations_blocked: Some(0),
        build_to_bundle_elapsed_ms: Some(842),
        first_candidate_passed: Some(true),
        repeated_diagnosis_count: Some(0),
        repeated_export_count: Some(0),
        task_completed: Some(true),
        notes: "Detected EDA_RATING_VIOLATION on C1 and patched voltage_rating_v to 10.0V via diff/apply."
            .to_string(),
    };
    let grade = grade_agent_workspace(&repo_sb, &task.id, &ws, Some(&transcript)).unwrap();
    assert_eq!(grade.status, CheckStatus::Pass, "{:?}", grade.diagnostics);
    assert_eq!(grade.data["scorecard"]["rework_count"], 1);
    assert_eq!(grade.data["scorecard"]["tool_call_count"], 6);
    assert_eq!(grade.data["scorecard"]["positive_pass_rate"], "5/5");
    assert_eq!(grade.data["scorecard"]["build_to_bundle_elapsed_ms"], 842);
    assert!(grade.data["scorecard"]["grading_duration_ms"].is_u64());
    assert_eq!(grade.data["scorecard"]["first_candidate_passed"], true);
    assert_eq!(grade.data["scorecard"]["task_completed"], true);
}

#[test]
fn alternative_valid_implementation_choices_pass_task_acceptance() {
    let repo_sb = ProjectSandbox::new(&repo_root()).unwrap();
    let tmp = ScopedTempDir::new("makey_wave8_alt").unwrap();

    // 1) Tier 2 voltage repair with an alternate valid Murata 25V capacitor MPN & matching BOM CSV
    let ws2 = tmp.path().join("t2_alt_mpn");
    copy_dir_all(&starter_for_task("tier2-repair-voltage-rating"), &ws2);
    let sb2 = ProjectSandbox::new(&ws2).unwrap();
    let (_, mut m2) = load_manifest(&sb2).unwrap();
    for p in &mut m2.parts {
        if p.ref_des == "C1" {
            p.mpn = "GRM21BR61E106KA73L".to_string();
            p.manufacturer = "Murata Electronics".to_string();
            p.voltage_rating_v = 25.0;
        }
    }
    apply_patch(&sb2, m2.revision, &json!({ "parts": m2.parts })).unwrap();
    let bom_path = ws2.join("fab/bom.csv");
    let bom_txt = std::fs::read_to_string(&bom_path).unwrap();
    std::fs::write(
        &bom_path,
        bom_txt.replace("CL21A106KPFNNNE", "GRM21BR61E106KA73L"),
    )
    .unwrap();

    let g2 = grade_agent_workspace(&repo_sb, "tier2-repair-voltage-rating", &ws2, None).unwrap();
    assert_eq!(g2.status, CheckStatus::Pass, "{:?}", g2.diagnostics);
    assert_eq!(g2.data["scorecard"]["positive_pass_rate"], "5/5");

    // 2) Tier 1 obstructed port repair widening cutout size slightly as a valid alternate choice
    let ws1 = tmp.path().join("t1_alt_cutout");
    copy_dir_all(&starter_for_task("tier1-repair-obstructed-port"), &ws1);
    let sb1 = ProjectSandbox::new(&ws1).unwrap();
    let (_, mut m1) = load_manifest(&sb1).unwrap();
    for c in &mut m1.mechanical.connector_cutouts {
        if c.name == "USB_C_UART" {
            c.cutout_center_mm = [2.4, 18.0, 10.0];
            c.cutout_size_mm = [13.0, 7.5];
        }
    }
    apply_patch(&sb1, m1.revision, &json!({ "mechanical": m1.mechanical })).unwrap();
    sync_enclosure_report(&sb1).unwrap();

    let g1 = grade_agent_workspace(&repo_sb, "tier1-repair-obstructed-port", &ws1, None).unwrap();
    assert_eq!(g1.status, CheckStatus::Pass, "{:?}", g1.diagnostics);
    assert_eq!(g1.data["scorecard"]["positive_pass_rate"], "5/5");
}

#[test]
fn unrelated_healthy_fixtures_fail_task_acceptance() {
    let repo_sb = ProjectSandbox::new(&repo_root()).unwrap();

    // Healthy Tier 1 custom-carrier fails Tier 2 desk-console grading
    let tier1_dir = repo_root().join("fixtures/fleet-lantern/custom-carrier");
    let chk1 = run_check(&ProjectSandbox::new(&tier1_dir).unwrap()).unwrap();
    assert_eq!(chk1.status, CheckStatus::Pass);
    let g_wrong_tier =
        grade_agent_workspace(&repo_sb, "tier2-repair-voltage-rating", &tier1_dir, None).unwrap();
    assert_eq!(g_wrong_tier.status, CheckStatus::Fail);
    assert!(
        g_wrong_tier
            .diagnostics
            .iter()
            .any(|d| d.code == "BENCH_TASK_REQUIREMENT_MISMATCH"),
        "{:?}",
        g_wrong_tier.diagnostics
    );

    // Healthy baseline-no-pcb fails Tier 1 custom-carrier port-repair grading
    let base_dir = repo_root().join("fixtures/fleet-lantern/baseline-no-pcb");
    let chk_base = run_check(&ProjectSandbox::new(&base_dir).unwrap()).unwrap();
    assert_eq!(chk_base.status, CheckStatus::Pass);
    let g_wrong_arch =
        grade_agent_workspace(&repo_sb, "tier1-repair-obstructed-port", &base_dir, None).unwrap();
    assert_eq!(g_wrong_arch.status, CheckStatus::Fail);
    assert!(
        g_wrong_arch
            .diagnostics
            .iter()
            .any(|d| d.code == "BENCH_TASK_REQUIREMENT_MISMATCH"),
        "{:?}",
        g_wrong_arch.diagnostics
    );
}

#[test]
fn cheating_feature_removal_and_rail_downgrade_fail_task_acceptance() {
    let repo_sb = ProjectSandbox::new(&repo_root()).unwrap();
    let tmp = ScopedTempDir::new("makey_wave8_cheat").unwrap();

    // 1) Lowering supply_voltage_v from 5.0V -> 3.3V makes 4.0V C1 pass generic check, MUST fail task_acceptance!
    let ws_volt = tmp.path().join("cheat_rail");
    copy_dir_all(&starter_for_task("tier2-repair-voltage-rating"), &ws_volt);
    let sb_volt = ProjectSandbox::new(&ws_volt).unwrap();
    apply_patch(
        &sb_volt,
        1,
        &json!({ "power_budget": { "supply_voltage_v": 3.3, "max_supply_current_ma": 500.0 } }),
    )
    .unwrap();
    assert_eq!(
        run_check(&sb_volt).unwrap().status,
        CheckStatus::Pass,
        "generic check allows 4.0V cap on downgraded 3.3V rail"
    );
    let g_volt =
        grade_agent_workspace(&repo_sb, "tier2-repair-voltage-rating", &ws_volt, None).unwrap();
    assert_eq!(g_volt.status, CheckStatus::Fail);
    assert!(
        g_volt
            .diagnostics
            .iter()
            .any(|d| d.code == "BENCH_TASK_REQUIREMENT_MISMATCH")
    );

    // 2) Deleting USB_C_UART cutout + resyncing CAD passes generic check, MUST fail task_acceptance!
    let ws_cut = tmp.path().join("cheat_cutout");
    copy_dir_all(&starter_for_task("tier1-repair-obstructed-port"), &ws_cut);
    let sb_cut = ProjectSandbox::new(&ws_cut).unwrap();
    let (_, mut m_cut) = load_manifest(&sb_cut).unwrap();
    m_cut.mechanical.connector_cutouts.clear();
    apply_patch(&sb_cut, 1, &json!({ "mechanical": m_cut.mechanical })).unwrap();
    sync_enclosure_report(&sb_cut).unwrap();
    assert_eq!(
        run_check(&sb_cut).unwrap().status,
        CheckStatus::Pass,
        "generic check passes once cutout requirement is deleted"
    );
    let g_cut =
        grade_agent_workspace(&repo_sb, "tier1-repair-obstructed-port", &ws_cut, None).unwrap();
    assert_eq!(g_cut.status, CheckStatus::Fail);
    assert!(
        g_cut
            .diagnostics
            .iter()
            .any(|d| d.code == "BENCH_TASK_REQUIREMENT_MISMATCH")
    );

    // 3) Submitting unmodified revision=1 positive fixture as repair output fails revision_advance check!
    let unmodified_t2 = repo_root().join("fixtures/benchmarks/tier2-desk-console");
    let g_unrev = grade_agent_workspace(
        &repo_sb,
        "tier2-repair-voltage-rating",
        &unmodified_t2,
        None,
    )
    .unwrap();
    assert_eq!(g_unrev.status, CheckStatus::Fail);
    assert!(
        g_unrev
            .diagnostics
            .iter()
            .any(|d| d.code == "BENCH_TASK_REQUIREMENT_MISMATCH")
    );
}

#[test]
fn missing_transcript_reports_unknown_not_observed_zero() {
    let repo_sb = ProjectSandbox::new(&repo_root()).unwrap();
    let t2_dir = repo_root().join("fixtures/benchmarks/tier2-desk-console");
    let grade =
        grade_agent_workspace(&repo_sb, "tier2-synthesize-desk-console", &t2_dir, None).unwrap();
    assert_eq!(grade.status, CheckStatus::Pass, "{:?}", grade.diagnostics);

    let sc = &grade.data["scorecard"];
    assert!(sc["inference_cost_usd"].is_null());
    assert!(sc["rework_count"].is_null());
    assert!(sc["tool_call_count"].is_null());
    assert!(sc["violations_blocked"].is_null());
    assert!(sc["build_to_bundle_elapsed_ms"].is_null());
    assert!(sc["first_candidate_passed"].is_null());
    assert!(sc["repeated_diagnosis_count"].is_null());
    assert!(sc["repeated_export_count"].is_null());
    assert!(sc["task_completed"].is_null());
    assert!(sc["grading_duration_ms"].is_u64());
    assert!(
        sc["unknowns"]
            .as_array()
            .unwrap()
            .iter()
            .any(|u| u.as_str().unwrap_or("").contains("physical fit"))
    );
}
