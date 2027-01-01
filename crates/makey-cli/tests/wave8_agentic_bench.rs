use makey_core::bench::{AgentRunTranscript, frozen_benchmark_tasks, grade_agent_workspace};
use makey_core::cad::sync_enclosure_report;
use makey_core::check::run_check;
use makey_core::ledger::{apply_patch, load_manifest};
use makey_core::sandbox::ProjectSandbox;
use makey_core::schema::{CheckStatus, EvidenceReport};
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
    let fixed: EvidenceReport =
        serde_json::from_value(check_fixed["result"]["structuredContent"].clone()).unwrap();
    assert!(fixed.structure_ok(), "{:?}", fixed.diagnostics);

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
    assert!(chk1.structure_ok());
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
    assert!(chk_base.structure_ok());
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
    assert!(
        run_check(&sb_volt).unwrap().structure_ok(),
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
    assert!(
        run_check(&sb_cut).unwrap().structure_ok(),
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
    assert_eq!(json!(grade.coverage_limits), sc["unknowns"]);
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

fn desk_candidate() -> (ScopedTempDir, ProjectSandbox) {
    let temp = ScopedTempDir::new("makey_desk_controls").unwrap();
    copy_dir_all(
        &starter_for_task("tier2-synthesize-desk-console"),
        temp.path(),
    );
    let sandbox = ProjectSandbox::new(temp.path()).unwrap();
    assert!(run_check(&sandbox).unwrap().structure_ok());
    (temp, sandbox)
}

fn require_diagnostics(sandbox: &ProjectSandbox, expected: &[&str]) {
    let report = run_check(sandbox).unwrap();
    assert_eq!(report.status, CheckStatus::Fail);
    for code in expected {
        assert!(
            report.diagnostics.iter().any(|d| d.code == *code),
            "missing {code} in {:?}",
            report.diagnostics
        );
    }
}

#[test]
fn desk_console_checks_mechanical_fit_and_manifest_evidence_together() {
    let (ws, sandbox) = desk_candidate();
    let path = ws.path().join("makey.project.json");
    let mut manifest: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    manifest["firmware"]["states"] = json!([]);
    manifest["parts"][0]["datasheet_revision"] = json!("");
    manifest["power_budget"]["max_supply_current_ma"] = json!(1);
    let mechanical = &mut manifest["mechanical"];
    mechanical["wall_thickness_mm"] = json!(1.0);
    mechanical["board_bbox_mm"] = json!([87, 21, 15]);
    mechanical["mounting_bosses"][0]["center_mm"][0] = json!(12);
    mechanical["button_openings"][0]["center_mm"][0] = json!(50);
    mechanical["enclosure_outer_mm"][1] = json!(52);
    std::fs::write(&path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    require_diagnostics(
        &sandbox,
        &[
            "CAD_THIN_WALL",
            "CAD_INSUFFICIENT_CAVITY_CLEARANCE",
            "CAD_BOSS_MISALIGNED",
            "CAD_BUTTON_MISALIGNED",
            "CAD_ANTENNA_KEEPOUT_VIOLATION",
            "CAD_BBOX_MISMATCH",
            "BOARD_DIMENSION_MISMATCH",
            "EDA_POWER_BUDGET_EXCEEDED",
            "EDA_MISSING_DATASHEET_OR_MPN",
            "FW_MISSING_STATES",
        ],
    );
    manifest["parts"] = json!([]);
    std::fs::write(&path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    require_diagnostics(&sandbox, &["EDA_EMPTY_BOM"]);
}

#[test]
fn desk_console_checks_schematic_and_board_in_both_directions() {
    let (ws, sandbox) = desk_candidate();
    let sch = ws.path().join("eda/desk_console.kicad_sch");
    let pcb = ws.path().join("eda/desk_console.kicad_pcb");
    let bad_sch = std::fs::read_to_string(&sch)
        .unwrap()
        .replace("(kicad_sch ", "(kicad_sch (erc_exclusions test) ")
        .replace("Reference\" \"U1", "Reference\" \"U99")
        .replace("Footprint\" \"Display:", "Footprint\" \"Other:")
        .replace("label \"I2C_SCL\"", "label \"MISSING\"");
    std::fs::write(sch, bad_sch).unwrap();
    require_diagnostics(
        &sandbox,
        &[
            "EDA_HIDDEN_EXCLUSION",
            "EDA_SCH_PCB_PARITY",
            "EDA_SCH_MISSING_NET_LABEL",
            "EDA_FOOTPRINT_MISMATCH",
        ],
    );
    let bad_board = std::fs::read_to_string(&pcb)
        .unwrap()
        .replace("(kicad_pcb ", "(kicad_pcb (drc_exclusions test) ");
    std::fs::write(pcb, bad_board).unwrap();
    let report = run_check(&sandbox).unwrap();
    assert_eq!(
        report
            .diagnostics
            .iter()
            .filter(|d| d.code == "EDA_HIDDEN_EXCLUSION")
            .count(),
        2
    );
}

#[test]
fn desk_console_checks_fabrication_inputs_before_export() {
    let (ws, sandbox) = desk_candidate();
    let fab = ws.path().join("fab");
    let bom = fab.join("bom.csv");
    let cpl = fab.join("cpl.csv");
    let drill = fab.join("gerbers/drill.drl");
    let headers = "Ref,Val,Package,PosX,PosY,Rot,Side\n";
    std::fs::write(fab.join("gerbers/F_Cu.gtl"), "incomplete").unwrap();
    std::fs::write(&drill, "M48").unwrap();
    std::fs::write(&bom, "").unwrap();
    std::fs::write(&cpl, headers).unwrap();
    require_diagnostics(
        &sandbox,
        &[
            "BUNDLE_INVALID_GERBER",
            "BUNDLE_INVALID_DRILL",
            "BUNDLE_BOM_MISMATCH",
            "BUNDLE_CPL_MISMATCH",
        ],
    );

    std::fs::remove_file(drill).unwrap();
    std::fs::write(&bom, "Ref,MPN,Qty,Footprint\nU1,other,4,wrong\n").unwrap();
    std::fs::write(&cpl, format!("{headers}U1,Board,Package,missing,0,0,top\n")).unwrap();
    require_diagnostics(&sandbox, &["BUNDLE_INCOMPLETE_FAB", "BUNDLE_CPL_MISMATCH"]);
    let report = run_check(&sandbox).unwrap();
    for reason in ["MPN mismatch", "quantity mismatch", "footprint mismatch"] {
        assert!(
            report
                .diagnostics
                .iter()
                .any(|d| d.code == "BUNDLE_BOM_MISMATCH" && d.message.contains(reason))
        );
    }
    std::fs::write(&cpl, format!("{headers}U1,Board,Package,0,0,0,top\n")).unwrap();
    require_diagnostics(&sandbox, &["BUNDLE_CPL_MISMATCH"]);
}

#[test]
fn desk_controls_reject_missing_or_unjustified_comparisons() {
    use makey_core::plan::run_plan;
    let (ws, sandbox) = desk_candidate();
    let path = ws.path().join("makey.project.json");
    let original: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    for code in [
        "PLAN_NO_ALTERNATIVES",
        "PLAN_UNKNOWN_SELECTED_ARCH",
        "PLAN_UNJUSTIFIED_CUSTOM_PCB",
    ] {
        let mut m = original.clone();
        match code {
            "PLAN_NO_ALTERNATIVES" => m["architectures"] = json!([]),
            "PLAN_UNKNOWN_SELECTED_ARCH" => m["selected_architecture"] = json!("absent"),
            _ => {
                for arch in m["architectures"].as_array_mut().unwrap() {
                    arch["justification"] = json!(" ");
                }
            }
        }
        std::fs::write(&path, serde_json::to_vec(&m).unwrap()).unwrap();
        let report = run_plan(&sandbox).unwrap();
        assert!(report.diagnostics.iter().any(|d| d.code == code), "{code}");
    }
}

#[test]
fn cli_scorecard_reports_a_missing_negative_control() {
    let tmp = ScopedTempDir::new("makey_scorecard_control").unwrap();
    let fixtures = tmp.path().join("fixtures");
    copy_dir_all(&repo_root().join("fixtures"), &fixtures);
    // A healthy replacement for an injected defect must fail the suite.
    std::fs::copy(
        fixtures.join("benchmarks/tier2-desk-console/makey.project.json"),
        fixtures.join("benchmarks/tier2-negatives/voltage-rating-violation/makey.project.json"),
    )
    .unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_makey"))
            .arg("--project-root")
            .arg(tmp.path())
            .args(args)
            .output()
            .unwrap()
    };
    let output = run(&["doctor", "--json"]);
    assert!(output.status.success());
    let doctor: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(doctor["data"], doctor["tool_versions"]);
    let output = run(&[
        "bench",
        "--grade-task",
        "tier1-repair-open-connection",
        "--json",
    ]);
    assert_eq!(output.status.code(), Some(1));
    let error: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("--candidate-dir")
    );
    let output = run(&["bench", "--out-md", "reports/control.md"]);
    assert_eq!(output.status.code(), Some(2), "{:?}", output);
    let report = std::fs::read_to_string(tmp.path().join("reports/control.md")).unwrap();
    assert!(report.contains("7/8") && report.contains("12/13"));
    assert_eq!(report.matches("**FAIL**").count(), 1);
    assert!(report.contains("Explicit Unknowns"));
}

#[test]
fn partial_keyed_mcp_patch_repairs_tier2_voltage_and_tier1_cutout_without_resending_arrays() {
    let repo_sb = ProjectSandbox::new(&repo_root()).unwrap();
    let tmp = ScopedTempDir::new("makey_wave8_keyed_patch").unwrap();

    // 1) Tier 2 voltage repair sending ONLY C1's ref_des and updated voltage_rating_v
    //    (preserves the other 10 parts and C1's mpn/value/footprint).
    let ws2 = tmp.path().join("t2_partial");
    copy_dir_all(&starter_for_task("tier2-repair-voltage-rating"), &ws2);
    let sb2 = ProjectSandbox::new(&ws2).unwrap();
    let partial_part_patch = json!({
        "parts": [{ "ref_des": "C1", "voltage_rating_v": 16.0 }]
    });
    let diff2 = makey_core::ledger::preview_diff(&sb2, &partial_part_patch).unwrap();
    assert_eq!(diff2.data["keyed_array_merge_applied"], true);
    let applied2 = apply_patch(&sb2, 1, &partial_part_patch).unwrap();
    assert_eq!(applied2.data["keyed_array_merge_applied"], true);
    let (_, m2) = load_manifest(&sb2).unwrap();
    assert_eq!(m2.parts.len(), 11);
    let c1 = m2.parts.iter().find(|p| p.ref_des == "C1").unwrap();
    assert_eq!(c1.voltage_rating_v, 16.0);
    assert_eq!(c1.mpn, "CL21A106KPFNNNE");

    let g2 = grade_agent_workspace(&repo_sb, "tier2-repair-voltage-rating", &ws2, None).unwrap();
    assert_eq!(g2.status, CheckStatus::Pass, "{:?}", g2.diagnostics);
    assert_eq!(g2.data["scorecard"]["positive_pass_rate"], "5/5");

    // Undo cleanly restores rev 1 with original 4.0V rating.
    let undone = makey_core::ledger::undo_last(&sb2).unwrap();
    assert_eq!(undone.project_revision, 1);
    let (_, restored) = load_manifest(&sb2).unwrap();
    assert_eq!(
        restored
            .parts
            .iter()
            .find(|p| p.ref_des == "C1")
            .unwrap()
            .voltage_rating_v,
        4.0
    );

    // 2) Tier 1 obstructed port repair sending ONLY USB_C_UART cutout_center_mm.
    let ws1 = tmp.path().join("t1_partial");
    copy_dir_all(&starter_for_task("tier1-repair-obstructed-port"), &ws1);
    let sb1 = ProjectSandbox::new(&ws1).unwrap();
    let partial_cutout_patch = json!({
        "mechanical": {
            "connector_cutouts": [{
                "name": "USB_C_UART",
                "cutout_center_mm": [2.4, 18.0, 10.0]
            }]
        }
    });
    let applied1 = apply_patch(&sb1, 1, &partial_cutout_patch).unwrap();
    assert_eq!(applied1.data["keyed_array_merge_applied"], true);
    sync_enclosure_report(&sb1).unwrap();
    let g1 = grade_agent_workspace(&repo_sb, "tier1-repair-obstructed-port", &ws1, None).unwrap();
    assert_eq!(g1.status, CheckStatus::Pass, "{:?}", g1.diagnostics);
    assert_eq!(g1.data["scorecard"]["positive_pass_rate"], "5/5");
}

#[test]
fn partial_keyed_patch_rejects_unknown_ref_des_and_duplicate_keys() {
    let tmp = ScopedTempDir::new("makey_wave8_keyed_neg").unwrap();
    let ws = tmp.path().join("t2_neg");
    copy_dir_all(&starter_for_task("tier2-repair-voltage-rating"), &ws);
    let sb = ProjectSandbox::new(&ws).unwrap();

    let unknown = json!({
        "parts": [{ "ref_des": "C999", "voltage_rating_v": 25.0 }]
    });
    let err_unknown = apply_patch(&sb, 1, &unknown).unwrap_err();
    assert!(
        err_unknown.to_string().contains("unknown ref_des 'C999'"),
        "{err_unknown}"
    );

    let duplicate = json!({
        "parts": [
            { "ref_des": "C1", "voltage_rating_v": 16.0 },
            { "ref_des": "C1", "voltage_rating_v": 25.0 }
        ]
    });
    let err_dup = apply_patch(&sb, 1, &duplicate).unwrap_err();
    assert!(
        err_dup.to_string().contains("duplicate 'ref_des' 'C1'"),
        "{err_dup}"
    );
}
