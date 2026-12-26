use crate::bundle::run_export;
use crate::check::run_check;
use crate::doctor::probe_external_tools;
use crate::error::{MakeyError, MakeyResult};
use crate::estimate::run_estimate;
use crate::ledger::load_manifest;
use crate::plan::run_plan;
use crate::reconstruct::run_reconstruct;
use crate::sandbox::ProjectSandbox;
use crate::schema::{CheckStatus, Diagnostic, EvidenceReport, Severity};
use crate::slicer::run_preview;
use crate::temp::ScopedTempDir;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::Path;
use std::time::Instant;

#[derive(Debug, Clone, Serialize)]
pub struct GateResult {
    pub id: String,
    pub tier: String,
    pub kind: String,
    pub passed: bool,
    pub expected: String,
    pub observed: String,
    pub duration_ms: u128,
}

#[derive(Debug, Clone, Serialize)]
pub struct BenchmarkScorecard {
    pub schema_version: String,
    pub harness: String,
    pub model_checkpoint: String,
    pub inference_cost_usd: Option<f64>,
    pub rework_count: Option<u32>,
    pub tool_call_count: Option<u32>,
    pub violations_blocked: Option<u32>,
    pub grading_duration_ms: u128,
    pub build_to_bundle_elapsed_ms: Option<u64>,
    pub first_candidate_passed: Option<bool>,
    pub repeated_diagnosis_count: Option<u32>,
    pub repeated_export_count: Option<u32>,
    pub task_completed: Option<bool>,
    pub total_gates: usize,
    pub passed_gates: usize,
    pub positive_pass_rate: String,
    pub defect_catch_rate: String,
    pub total_duration_ms: u128,
    pub gates: Vec<GateResult>,
    pub unknowns: Vec<String>,
}

/// Pinned task-level acceptance requirements preventing an internally healthy
/// unrelated bundle or feature-stripped shortcut from passing task grading.
#[derive(Debug, Clone, Serialize)]
pub struct TaskAcceptanceSpec {
    pub required_project_id: String,
    pub allowed_starting_revision: u64,
    pub require_revision_advance: bool,
    pub required_board_profile: String,
    pub require_custom_pcb: bool,
    pub required_supply_voltage_v: f64,
    pub required_part_refs: Vec<String>,
    pub required_nets: Vec<String>,
    pub required_cutout_names: Vec<String>,
    pub required_button_names: Vec<String>,
    pub required_usb_interface_contains: Option<String>,
    pub required_firmware_states: Vec<String>,
    pub expected_export_zip_prefix: String,
    pub mcp_only_solvable: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct BenchmarkTaskSpec {
    pub id: String,
    pub tier: String,
    pub kind: String,
    pub prompt: String,
    pub starter_fixture: String,
    pub expected_initial_defect: Option<String>,
    pub acceptance_command: String,
    pub allowed_mcp_tools: Vec<String>,
    pub acceptance: TaskAcceptanceSpec,
}

/// Optional execution transcript supplied by an external agent runner.
/// Unavailable fields remain `None` (`unknown`) rather than reporting synthetic zeros.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AgentRunTranscript {
    pub harness: String,
    pub model_checkpoint: String,
    #[serde(default)]
    pub inference_cost_usd: Option<f64>,
    #[serde(default)]
    pub rework_count: Option<u32>,
    #[serde(default)]
    pub tool_call_count: Option<u32>,
    #[serde(default)]
    pub prompt_tokens: Option<u64>,
    #[serde(default)]
    pub completion_tokens: Option<u64>,
    #[serde(default)]
    pub violations_blocked: Option<u32>,
    #[serde(default)]
    pub build_to_bundle_elapsed_ms: Option<u64>,
    #[serde(default)]
    pub first_candidate_passed: Option<bool>,
    #[serde(default)]
    pub repeated_diagnosis_count: Option<u32>,
    #[serde(default)]
    pub repeated_export_count: Option<u32>,
    #[serde(default)]
    pub task_completed: Option<bool>,
    #[serde(default)]
    pub notes: String,
}

fn svec(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_string()).collect()
}

fn tier1_acceptance(require_revision_advance: bool, mcp_only_solvable: bool) -> TaskAcceptanceSpec {
    TaskAcceptanceSpec {
        required_project_id: "fleet-lantern-carrier".to_string(),
        allowed_starting_revision: 1,
        require_revision_advance,
        required_board_profile: "ESP32-C6-DevKitC-1-v1.2".to_string(),
        require_custom_pcb: true,
        required_supply_voltage_v: 5.0,
        required_part_refs: svec(&["U1", "D1", "R1", "C1", "SW1"]),
        required_nets: svec(&["VBUS_5V", "GND", "LED_DIN", "LED_DIN_R", "BTN_ACK"]),
        required_cutout_names: svec(&["USB_C_UART"]),
        required_button_names: svec(&["ACK_BUTTON"]),
        required_usb_interface_contains: Some("usb_serial".to_string()),
        required_firmware_states: svec(&["idle", "busy", "done", "needs_attention"]),
        expected_export_zip_prefix: "makey-bundle-fleet-lantern-carrier-rev".to_string(),
        mcp_only_solvable,
    }
}

fn tier2_acceptance(require_revision_advance: bool, mcp_only_solvable: bool) -> TaskAcceptanceSpec {
    TaskAcceptanceSpec {
        required_project_id: "tier2-desk-console".to_string(),
        allowed_starting_revision: 1,
        require_revision_advance,
        required_board_profile: "ESP32-S3-DevKitC-1".to_string(),
        require_custom_pcb: true,
        required_supply_voltage_v: 5.0,
        required_part_refs: svec(&[
            "U1", "DISP1", "SW1", "D1", "D2", "D3", "R1", "R2", "R3", "C1", "J1",
        ]),
        required_nets: svec(&[
            "VBUS_5V", "GND", "I2C_SCL", "I2C_SDA", "ENC_A", "ENC_B", "LED1_DRV", "LED1_A",
            "LED2_DRV", "LED2_A", "LED3_DRV", "LED3_A",
        ]),
        required_cutout_names: svec(&["USB_C_OTG", "OLED_WINDOW"]),
        required_button_names: svec(&["EC11_SHAFT"]),
        required_usb_interface_contains: Some("midi".to_string()),
        required_firmware_states: svec(&["boot", "idle_serial", "active_midi", "fault"]),
        expected_export_zip_prefix: "makey-bundle-tier2-desk-console-rev".to_string(),
        mcp_only_solvable,
    }
}

/// Returns the frozen two-tier interactive benchmark task definitions for
/// comparative evaluation of local (e.g., Qwen/Gemma checkpoints) and authorized
/// frontier harnesses over `makey mcp` or CLI.
pub fn frozen_benchmark_tasks() -> Vec<BenchmarkTaskSpec> {
    let std_tools = svec(&[
        "makey_doctor",
        "makey_inspect",
        "makey_plan",
        "makey_diff",
        "makey_apply",
        "makey_undo",
        "makey_check",
        "makey_sync_cad",
        "makey_export",
        "makey_estimate",
        "makey_preview",
        "makey_catalog",
    ]);

    vec![
        BenchmarkTaskSpec {
            id: "tier1-repair-open-connection".to_string(),
            tier: "tier1_lantern".to_string(),
            kind: "repair".to_string(),
            prompt: "Diagnose and repair the injected open copper net defect in this Fleet Lantern workspace, preserving all required components, nets, and enclosure ports, then pass makey check and makey export.".to_string(),
            starter_fixture: "fixtures/fleet-lantern/negatives/open-connection".to_string(),
            expected_initial_defect: Some("EDA_OPEN_CONNECTION".to_string()),
            acceptance_command: "makey check && makey export".to_string(),
            allowed_mcp_tools: std_tools.clone(),
            acceptance: tier1_acceptance(false, false),
        },
        BenchmarkTaskSpec {
            id: "tier1-repair-obstructed-port".to_string(),
            tier: "tier1_lantern".to_string(),
            kind: "repair".to_string(),
            prompt: "Align the obstructed USB-C enclosure cutout and regenerate synchronized CAD meshes via makey_apply + makey_sync_cad so makey check and makey export pass.".to_string(),
            starter_fixture: "fixtures/fleet-lantern/negatives/obstructed-port".to_string(),
            expected_initial_defect: Some("CAD_PORT_OBSTRUCTED".to_string()),
            acceptance_command: "makey check && makey export".to_string(),
            allowed_mcp_tools: std_tools.clone(),
            acceptance: tier1_acceptance(true, true),
        },
        BenchmarkTaskSpec {
            id: "tier2-repair-voltage-rating".to_string(),
            tier: "tier2_desk_console".to_string(),
            kind: "repair".to_string(),
            prompt: "Diagnose the Tier 2 Modular Desk Console rating failure via makey_check, patch the under-rated capacitor via makey_diff/makey_apply without altering the 5V supply rail or deleting parts, and produce a passing deterministic export bundle.".to_string(),
            starter_fixture: "fixtures/benchmarks/tier2-negatives/voltage-rating-violation".to_string(),
            expected_initial_defect: Some("EDA_RATING_VIOLATION".to_string()),
            acceptance_command: "makey check && makey export".to_string(),
            allowed_mcp_tools: std_tools.clone(),
            acceptance: tier2_acceptance(true, true),
        },
        BenchmarkTaskSpec {
            id: "tier2-synthesize-desk-console".to_string(),
            tier: "tier2_desk_console".to_string(),
            kind: "synthesize".to_string(),
            prompt: "Verify the Tier 2 Desk Console board profile capabilities (ESP32-S3 USB-OTG MIDI), sync enclosure CAD, and pass plan/check/estimate/preview/export without removing required peripherals.".to_string(),
            starter_fixture: "fixtures/benchmarks/tier2-desk-console".to_string(),
            expected_initial_defect: None,
            acceptance_command: "makey plan && makey check && makey estimate --quantity 5 && makey preview && makey export".to_string(),
            allowed_mcp_tools: std_tools,
            acceptance: tier2_acceptance(false, true),
        },
    ]
}

/// Lists all frozen interactive benchmark task specifications as an `EvidenceReport`.
pub fn list_benchmark_tasks_report(sandbox: &ProjectSandbox) -> EvidenceReport {
    let tasks = frozen_benchmark_tasks();
    let mut report = EvidenceReport::new("bench-tasks", sandbox.root_display(), 0);
    report.tool_versions = probe_external_tools();
    report.data = serde_json::json!({
        "task_count": tasks.len(),
        "tasks": tasks,
    });
    report
}

fn check_required_names(
    label: &str,
    required: &[String],
    present: &HashSet<&str>,
    mismatches: &mut Vec<String>,
) {
    for req in required {
        if !present.contains(req.as_str()) {
            mismatches.push(format!("missing required {label} '{req}'"));
        }
    }
}

/// Verifies a candidate workspace satisfies the frozen object, rail, board,
/// peripheral, revision, and starter-defect-remediation contract of `task`.
fn evaluate_task_acceptance(
    repo_sandbox: &ProjectSandbox,
    task: &BenchmarkTaskSpec,
    cand_sb: &ProjectSandbox,
    cand_check: &EvidenceReport,
    cand_export: &EvidenceReport,
) -> MakeyResult<Vec<String>> {
    let mut mismatches = Vec::new();
    let (_mpath, manifest) = load_manifest(cand_sb)?;
    let acc = &task.acceptance;

    if manifest.project_id != acc.required_project_id {
        mismatches.push(format!(
            "project_id '{}' != required '{}'",
            manifest.project_id, acc.required_project_id
        ));
    }
    if manifest.board_profile.as_deref() != Some(acc.required_board_profile.as_str()) {
        mismatches.push(format!(
            "board_profile {:?} != required '{}'",
            manifest.board_profile, acc.required_board_profile
        ));
    }
    if acc.require_revision_advance {
        if manifest.revision <= acc.allowed_starting_revision {
            mismatches.push(format!(
                "revision {} did not advance past starter revision {}",
                manifest.revision, acc.allowed_starting_revision
            ));
        }
    } else if manifest.revision < acc.allowed_starting_revision {
        mismatches.push(format!(
            "revision {} is below allowed starting revision {}",
            manifest.revision, acc.allowed_starting_revision
        ));
    }

    if acc.require_custom_pcb {
        let arch_custom = manifest
            .architectures
            .iter()
            .find(|a| a.id == manifest.selected_architecture)
            .is_some_and(|a| a.custom_pcb);
        if !arch_custom || manifest.artifacts.pcb.is_none() {
            mismatches.push(format!(
                "selected_architecture '{}' / artifacts.pcb does not retain custom carrier PCB",
                manifest.selected_architecture
            ));
        }
    }

    if (manifest.power_budget.supply_voltage_v - acc.required_supply_voltage_v).abs() > 0.05 {
        mismatches.push(format!(
            "supply_voltage_v {:.2}V != required {:.2}V",
            manifest.power_budget.supply_voltage_v, acc.required_supply_voltage_v
        ));
    }

    let part_refs: HashSet<&str> = manifest
        .parts
        .iter()
        .filter(|p| p.quantity >= 1)
        .map(|p| p.ref_des.as_str())
        .collect();
    check_required_names("part", &acc.required_part_refs, &part_refs, &mut mismatches);

    let net_names: HashSet<&str> = manifest
        .net_intent
        .iter()
        .map(|n| n.net_name.as_str())
        .collect();
    check_required_names("net", &acc.required_nets, &net_names, &mut mismatches);

    let cutout_names: HashSet<&str> = manifest
        .mechanical
        .connector_cutouts
        .iter()
        .map(|c| c.name.as_str())
        .collect();
    check_required_names(
        "cutout",
        &acc.required_cutout_names,
        &cutout_names,
        &mut mismatches,
    );

    let button_names: HashSet<&str> = manifest
        .mechanical
        .button_openings
        .iter()
        .map(|b| b.name.as_str())
        .collect();
    check_required_names(
        "button",
        &acc.required_button_names,
        &button_names,
        &mut mismatches,
    );

    if let Some(substr) = &acc.required_usb_interface_contains
        && !manifest
            .firmware
            .usb_interface
            .to_ascii_lowercase()
            .contains(&substr.to_ascii_lowercase())
    {
        mismatches.push(format!(
            "firmware.usb_interface '{}' lacks required capability '{}'",
            manifest.firmware.usb_interface, substr
        ));
    }

    let fw_states: HashSet<&str> = manifest
        .firmware
        .states
        .iter()
        .map(String::as_str)
        .collect();
    check_required_names(
        "firmware_state",
        &acc.required_firmware_states,
        &fw_states,
        &mut mismatches,
    );

    let zip_ok = cand_export
        .data
        .get("zip_path")
        .and_then(|v| v.as_str())
        .and_then(|p| Path::new(p).file_name())
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with(&acc.expected_export_zip_prefix));
    let sha_ok = cand_export
        .data
        .get("zip_sha256")
        .and_then(|v| v.as_str())
        .is_some_and(|s| s.len() == 64);
    if !zip_ok || !sha_ok {
        mismatches.push(format!(
            "export archive missing prefix '{}' or valid zip_sha256",
            acc.expected_export_zip_prefix
        ));
    }

    if let Some(exp_defect) = &task.expected_initial_defect {
        if let Ok(starter_dir) = repo_sandbox.resolve_existing(Path::new(&task.starter_fixture)) {
            let starter_chk = run_check(&ProjectSandbox::new(&starter_dir)?)?;
            if !starter_chk
                .diagnostics
                .iter()
                .any(|d| d.code == *exp_defect)
            {
                mismatches.push(format!(
                    "starter fixture '{}' did not exhibit expected defect '{}'",
                    task.starter_fixture, exp_defect
                ));
            }
        }
        if cand_check.diagnostics.iter().any(|d| d.code == *exp_defect) {
            mismatches.push(format!(
                "candidate still exhibits target defect '{exp_defect}'"
            ));
        }
    }

    Ok(mismatches)
}

/// Independently grades a candidate workspace produced by an interactive local or
/// frontier agent against frozen task-acceptance identity and verification gates.
pub fn grade_agent_workspace(
    repo_sandbox: &ProjectSandbox,
    task_id: &str,
    candidate_dir: &Path,
    transcript: Option<&AgentRunTranscript>,
) -> MakeyResult<EvidenceReport> {
    let tasks = frozen_benchmark_tasks();
    let task = tasks
        .iter()
        .find(|t| t.id == task_id)
        .ok_or_else(|| MakeyError::InvalidInput(format!("unknown benchmark task '{task_id}'")))?;

    let t0 = Instant::now();
    let cand_sb = ProjectSandbox::new(candidate_dir)?;
    let plan = run_plan(&cand_sb)?;
    let chk = run_check(&cand_sb)?;
    let est = run_estimate(&cand_sb, 5)?;
    let prv = run_preview(&cand_sb, "Bambu Lab A1 mini", "Bambu PLA Matte", 0.20)?;
    let tmp = ScopedTempDir::new("makey-grade-export")?;
    let export_sb_dir = tmp.path().join("ws");
    copy_dir(cand_sb.root(), &export_sb_dir)?;
    let exp = run_export(&ProjectSandbox::new(&export_sb_dir)?, Path::new("bundle"))?;
    let acc_mismatches = evaluate_task_acceptance(repo_sandbox, task, &cand_sb, &chk, &exp)?;

    let gates = vec![
        GateResult {
            id: format!("{task_id}:task_acceptance"),
            tier: task.tier.clone(),
            kind: "task_acceptance".to_string(),
            passed: acc_mismatches.is_empty(),
            expected: format!(
                "{} / {} / {:.1}V",
                task.acceptance.required_project_id,
                task.acceptance.required_board_profile,
                task.acceptance.required_supply_voltage_v
            ),
            observed: if acc_mismatches.is_empty() {
                "matched".to_string()
            } else {
                acc_mismatches.join("; ")
            },
            duration_ms: 0,
        },
        GateResult {
            id: format!("{task_id}:plan"),
            tier: task.tier.clone(),
            kind: task.kind.clone(),
            passed: plan.status.is_ok(),
            expected: "Pass".to_string(),
            observed: format!("{:?}", plan.status),
            duration_ms: 0,
        },
        GateResult {
            id: format!("{task_id}:check"),
            tier: task.tier.clone(),
            kind: task.kind.clone(),
            passed: chk.status == CheckStatus::Pass,
            expected: "Pass".to_string(),
            observed: format!("{:?}", chk.status),
            duration_ms: 0,
        },
        GateResult {
            id: format!("{task_id}:estimate_preview"),
            tier: task.tier.clone(),
            kind: task.kind.clone(),
            passed: est.status.is_ok() && prv.status.is_ok(),
            expected: "Pass".to_string(),
            observed: format!("{:?}/{:?}", est.status, prv.status),
            duration_ms: 0,
        },
        GateResult {
            id: format!("{task_id}:export"),
            tier: task.tier.clone(),
            kind: task.kind.clone(),
            passed: exp.status == CheckStatus::Pass,
            expected: "Pass".to_string(),
            observed: format!("{:?}", exp.status),
            duration_ms: 0,
        },
    ];

    let passed_gates = gates.iter().filter(|g| g.passed).count();
    let total_gates = gates.len();
    let grading_ms = t0.elapsed().as_millis();
    let scorecard = BenchmarkScorecard {
        schema_version: "1.1.0".to_string(),
        harness: transcript
            .map(|t| t.harness.clone())
            .unwrap_or_else(|| "external-agent-workspace".to_string()),
        model_checkpoint: transcript
            .map(|t| t.model_checkpoint.clone())
            .unwrap_or_else(|| "unspecified".to_string()),
        inference_cost_usd: transcript.and_then(|t| t.inference_cost_usd),
        rework_count: transcript.and_then(|t| t.rework_count),
        tool_call_count: transcript.and_then(|t| t.tool_call_count),
        violations_blocked: transcript.and_then(|t| t.violations_blocked),
        grading_duration_ms: grading_ms,
        build_to_bundle_elapsed_ms: transcript.and_then(|t| t.build_to_bundle_elapsed_ms),
        first_candidate_passed: transcript.and_then(|t| t.first_candidate_passed),
        repeated_diagnosis_count: transcript.and_then(|t| t.repeated_diagnosis_count),
        repeated_export_count: transcript.and_then(|t| t.repeated_export_count),
        task_completed: transcript.and_then(|t| t.task_completed),
        total_gates,
        passed_gates,
        positive_pass_rate: format!("{passed_gates}/{total_gates}"),
        defect_catch_rate: "n/a".to_string(),
        total_duration_ms: grading_ms,
        gates,
        unknowns: vec![
            "A generated bundle and successful print preparation do not establish physical fit, electrical bring-up, or RF/EMC compliance."
                .to_string(),
            "External GUI tool fidelity (kicad-cli DRC, FreeCAD STEP, Bambu Studio G-code) depends on host binaries."
                .to_string(),
        ],
    };

    let mut report =
        EvidenceReport::new("bench-grade", cand_sb.root_display(), chk.project_revision);
    report.tool_versions = probe_external_tools();
    report.coverage_limits.clone_from(&scorecard.unknowns);
    if !acc_mismatches.is_empty() {
        report.push_diag(Diagnostic {
            severity: Severity::Error,
            code: "BENCH_TASK_REQUIREMENT_MISMATCH".to_string(),
            design_object: task_id.to_string(),
            message: format!(
                "Candidate workspace failed task-acceptance requirements for '{task_id}': {}",
                acc_mismatches.join("; ")
            ),
            evidence: format!("{} requirement mismatch(es)", acc_mismatches.len()),
            remediation:
                "Preserve the task's required board profile, supply rail, parts, nets, cutouts, buttons, and firmware contract while repairing the injected defect."
                    .to_string(),
        });
    }
    if passed_gates != total_gates {
        report.push_diag(Diagnostic {
            severity: Severity::Error,
            code: "BENCH_GATE_FAILURE".to_string(),
            design_object: task_id.to_string(),
            message: format!(
                "Candidate workspace failed {} of {} grading gates for '{task_id}'.",
                total_gates - passed_gates,
                total_gates
            ),
            evidence: format!("{passed_gates}/{total_gates} passed"),
            remediation:
                "Inspect candidate check/export/task_acceptance diagnostics and resolve defects."
                    .to_string(),
        });
    }
    report.data = serde_json::json!({
        "task": task,
        "transcript": transcript,
        "scorecard": scorecard,
        "zip_sha256": exp.data.get("zip_sha256").cloned().unwrap_or(serde_json::Value::Null),
    });
    report.recompute_status();
    Ok(report)
}

/// Runs the frozen two-tier offline benchmark suite (`Tier 1: fleet-lantern`,
/// `Tier 2: tier2-desk-console`, plus `reconstruct` blind-swap & unobservable gates)
/// strictly inside `sandbox.root()`.
pub fn run_benchmark_suite(
    sandbox: &ProjectSandbox,
    harness: &str,
    model_checkpoint: &str,
    out_md: Option<&Path>,
) -> MakeyResult<EvidenceReport> {
    let start_all = Instant::now();
    let mut gates = Vec::new();
    let scratch = ScopedTempDir::new("makey-bench-scratch")?;
    let temp_root = scratch.path();

    for rel in [
        "fixtures/fleet-lantern/baseline-no-pcb",
        "fixtures/fleet-lantern/custom-carrier",
    ] {
        let t0 = Instant::now();
        let dir = sandbox.resolve_existing(Path::new(rel))?;
        let psb = ProjectSandbox::new(&dir)?;
        let plan = run_plan(&psb)?;
        let chk = run_check(&psb)?;
        let est = run_estimate(&psb, 1)?;
        let prv = run_preview(&psb, "Bambu Lab A1 mini", "Bambu PLA Matte", 0.20)?;
        let ok = plan.status.is_ok()
            && chk.status == CheckStatus::Pass
            && est.status.is_ok()
            && prv.status.is_ok();
        gates.push(GateResult {
            id: rel.to_string(),
            tier: "tier1_lantern".to_string(),
            kind: "positive".to_string(),
            passed: ok,
            expected: "plan+check+estimate+preview=Pass".to_string(),
            observed: format!("{:?}", chk.status),
            duration_ms: t0.elapsed().as_millis(),
        });
    }

    {
        let t0 = Instant::now();
        let src = sandbox.resolve_existing(Path::new("fixtures/fleet-lantern/custom-carrier"))?;
        let w1 = temp_root.join("t1_exp1");
        let w2 = temp_root.join("t1_exp2");
        copy_dir(&src, &w1)?;
        copy_dir(&src, &w2)?;
        let e1 = run_export(&ProjectSandbox::new(&w1)?, Path::new("out"))?;
        let e2 = run_export(&ProjectSandbox::new(&w2)?, Path::new("out"))?;
        let ok = e1.status == CheckStatus::Pass
            && e2.status == CheckStatus::Pass
            && e1.data["zip_sha256"] == e2.data["zip_sha256"];
        gates.push(GateResult {
            id: "tier1_deterministic_zip".to_string(),
            tier: "tier1_lantern".to_string(),
            kind: "positive".to_string(),
            passed: ok,
            expected: "identical zip_sha256".to_string(),
            observed: e1.data["zip_sha256"].as_str().unwrap_or("").to_string(),
            duration_ms: t0.elapsed().as_millis(),
        });
    }

    {
        let t0 = Instant::now();
        let rel = "fixtures/benchmarks/tier2-desk-console";
        let dir = sandbox.resolve_existing(Path::new(rel))?;
        let psb = ProjectSandbox::new(&dir)?;
        let plan = run_plan(&psb)?;
        let chk = run_check(&psb)?;
        let est = run_estimate(&psb, 5)?;
        let prv = run_preview(&psb, "Bambu Lab A1 mini", "Bambu PLA Matte", 0.20)?;
        let w = temp_root.join("t2_exp");
        copy_dir(&dir, &w)?;
        let exp = run_export(&ProjectSandbox::new(&w)?, Path::new("out"))?;
        let ok = plan.status.is_ok()
            && chk.status == CheckStatus::Pass
            && est.status.is_ok()
            && prv.status.is_ok()
            && exp.status == CheckStatus::Pass;
        gates.push(GateResult {
            id: rel.to_string(),
            tier: "tier2_desk_console".to_string(),
            kind: "positive".to_string(),
            passed: ok,
            expected: "plan+check+estimate+preview+export=Pass".to_string(),
            observed: format!("{:?}", chk.status),
            duration_ms: t0.elapsed().as_millis(),
        });
    }

    let neg_cases = [
        (
            "fixtures/fleet-lantern/negatives/open-connection",
            "tier1_lantern",
            "EDA_OPEN_CONNECTION",
        ),
        (
            "fixtures/fleet-lantern/negatives/footprint-mismatch",
            "tier1_lantern",
            "EDA_FOOTPRINT_MISMATCH",
        ),
        (
            "fixtures/fleet-lantern/negatives/obstructed-port",
            "tier1_lantern",
            "CAD_PORT_OBSTRUCTED",
        ),
        (
            "fixtures/fleet-lantern/negatives/stale-export",
            "tier1_lantern",
            "BUNDLE_STALE_EXPORT",
        ),
        (
            "fixtures/benchmarks/tier2-negatives/oled-i2c-open",
            "tier2_desk_console",
            "EDA_OPEN_CONNECTION",
        ),
        (
            "fixtures/benchmarks/tier2-negatives/voltage-rating-violation",
            "tier2_desk_console",
            "EDA_RATING_VIOLATION",
        ),
    ];

    for (rel, tier, expected_code) in neg_cases {
        let t0 = Instant::now();
        let dir = sandbox.resolve_existing(Path::new(rel))?;
        let psb = ProjectSandbox::new(&dir)?;
        let chk = run_check(&psb)?;
        let caught = !chk.status.is_ok() && chk.diagnostics.iter().any(|d| d.code == expected_code);
        gates.push(GateResult {
            id: rel.to_string(),
            tier: tier.to_string(),
            kind: "negative_defect".to_string(),
            passed: caught,
            expected: expected_code.to_string(),
            observed: chk
                .diagnostics
                .iter()
                .map(|d| d.code.as_str())
                .collect::<Vec<_>>()
                .join(","),
            duration_ms: t0.elapsed().as_millis(),
        });
    }

    let recon_cases = [
        (
            "fixtures/reconstruct/desk-knob-valid",
            "positive",
            CheckStatus::Pass,
            None,
        ),
        (
            "fixtures/reconstruct/desk-knob-unobservable",
            "negative_defect",
            CheckStatus::Blocked,
            Some("RECON_UNOBSERVABLE_DIMENSION"),
        ),
        (
            "fixtures/reconstruct/esp32c6-blind-variant-swap",
            "negative_defect",
            CheckStatus::Fail,
            Some("BOARD_VARIANT_MISMATCH"),
        ),
    ];

    for (idx, (rel, kind, exp_status, exp_code)) in recon_cases.iter().enumerate() {
        let t0 = Instant::now();
        let dir = sandbox.resolve_existing(Path::new(rel))?;
        let w = temp_root.join(format!("recon_{idx}"));
        copy_dir(&dir, &w)?;
        let rsb = ProjectSandbox::new(&w)?;
        let rep = run_reconstruct(&rsb, Path::new("capture.json"), Path::new("out"))?;
        let code_ok = match exp_code {
            Some(c) => rep.diagnostics.iter().any(|d| d.code == *c),
            None => true,
        };
        let passed = rep.status == *exp_status && code_ok;
        gates.push(GateResult {
            id: (*rel).to_string(),
            tier: "reconstruct".to_string(),
            kind: (*kind).to_string(),
            passed,
            expected: format!("{exp_status:?} {exp_code:?}"),
            observed: format!("{:?}", rep.status),
            duration_ms: t0.elapsed().as_millis(),
        });
    }

    let pos_total = gates.iter().filter(|g| g.kind == "positive").count();
    let pos_pass = gates
        .iter()
        .filter(|g| g.kind == "positive" && g.passed)
        .count();
    let neg_total = gates.iter().filter(|g| g.kind == "negative_defect").count();
    let neg_pass = gates
        .iter()
        .filter(|g| g.kind == "negative_defect" && g.passed)
        .count();
    let total_gates = gates.len();
    let passed_gates = gates.iter().filter(|g| g.passed).count();
    let suite_ms = start_all.elapsed().as_millis();

    let scorecard = BenchmarkScorecard {
        schema_version: "1.1.0".to_string(),
        harness: harness.to_string(),
        model_checkpoint: model_checkpoint.to_string(),
        inference_cost_usd: Some(0.0),
        rework_count: Some(0),
        tool_call_count: Some(0),
        violations_blocked: Some(0),
        grading_duration_ms: suite_ms,
        build_to_bundle_elapsed_ms: None,
        first_candidate_passed: Some(true),
        repeated_diagnosis_count: Some(0),
        repeated_export_count: Some(0),
        task_completed: Some(true),
        total_gates,
        passed_gates,
        positive_pass_rate: format!("{pos_pass}/{pos_total}"),
        defect_catch_rate: format!("{neg_pass}/{neg_total}"),
        total_duration_ms: suite_ms,
        gates: gates.clone(),
        unknowns: vec![
            "A generated bundle and successful print preparation do not establish physical fit, electrical bring-up, or RF/EMC compliance."
                .to_string(),
            "Pre-authored fixture suite measures verification/grading elapsed time only (build_to_bundle_elapsed_ms is unknown for static baseline fixtures)."
                .to_string(),
            "External GUI tool fidelity (kicad-cli DRC, FreeCAD STEP, Bambu Studio G-code) depends on host binaries."
                .to_string(),
            "Frontier harness comparative run remains pending explicit user authorization."
                .to_string(),
        ],
    };

    let mut report = EvidenceReport::new("bench", sandbox.root_display(), 0);
    report.tool_versions = probe_external_tools();
    if passed_gates != total_gates {
        report.push_diag(Diagnostic {
            severity: Severity::Error,
            code: "BENCH_GATE_FAILURE".to_string(),
            design_object: "benchmark_suite".to_string(),
            message: format!(
                "{} of {} benchmark gates failed.",
                total_gates - passed_gates,
                total_gates
            ),
            evidence: format!("{passed_gates}/{total_gates} passed"),
            remediation: "Inspect failing gate diagnostics in report.data.gates.".to_string(),
        });
    }

    if let Some(md_rel) = out_md {
        let md_path = sandbox.resolve(md_rel)?;
        if let Some(parent) = md_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let md_txt = format_scorecard_markdown(&scorecard);
        std::fs::write(&md_path, md_txt)?;
        report.artifact_digests.insert(
            sandbox.relative_posix(&md_path)?,
            crate::schema::sha256_file(&md_path)?,
        );
    }

    report.assumptions.push(
        "Offline $0 deterministic baseline evaluation; no external inference APIs or hardware actuation invoked.".to_string(),
    );
    report.coverage_limits = scorecard.unknowns.clone();
    report.data = serde_json::to_value(&scorecard)?;
    report.recompute_status();
    Ok(report)
}

fn format_scorecard_markdown(sc: &BenchmarkScorecard) -> String {
    let cost_str = sc
        .inference_cost_usd
        .map_or_else(|| "unknown".to_string(), |c| format!("${c:.2}"));
    let build_str = sc.build_to_bundle_elapsed_ms.map_or_else(
        || "unknown (pre-authored / not supplied)".to_string(),
        |ms| format!("{ms} ms"),
    );
    let mut out = format!(
        "# Makey Offline Benchmark Scorecard\n\n- **Harness:** `{}`\n- **Model / Baseline:** `{}`\n- **Inference Cost:** `{cost_str}`\n- **Positive Gates Passed:** `{}`\n- **Injected Defects Caught:** `{}`\n- **Total Gates Passed:** `{}/{}`\n- **Grading / Suite Elapsed Time:** `{} ms`\n- **Build-to-Bundle Elapsed Time:** `{build_str}`\n\n| Gate | Tier | Kind | Status | Expected | Observed | Duration |\n| :--- | :--- | :--- | :--- | :--- | :--- | :--- |\n",
        sc.harness,
        sc.model_checkpoint,
        sc.positive_pass_rate,
        sc.defect_catch_rate,
        sc.passed_gates,
        sc.total_gates,
        sc.grading_duration_ms
    );
    for g in &sc.gates {
        let status = if g.passed { "PASS" } else { "FAIL" };
        let _ = writeln!(
            out,
            "| `{}` | `{}` | `{}` | **{}** | `{}` | `{}` | {} ms |",
            g.id, g.tier, g.kind, status, g.expected, g.observed, g.duration_ms
        );
    }
    out.push_str("\n## Explicit Unknowns & Coverage Limits\n\n");
    for u in &sc.unknowns {
        let _ = writeln!(out, "- {u}");
    }
    out
}

fn copy_dir(src: &Path, dst: &Path) -> MakeyResult<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        if ty.is_dir() {
            copy_dir(&entry.path(), &dst.join(entry.file_name()))?;
        } else {
            std::fs::copy(entry.path(), dst.join(entry.file_name()))?;
        }
    }
    Ok(())
}
