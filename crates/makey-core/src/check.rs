use crate::bundle::verify_bundle_files;
use crate::cad::verify_cad;
use crate::doctor::probe_external_tools;
use crate::eda::verify_eda;
use crate::error::MakeyResult;
use crate::ledger::load_manifest;
use crate::sandbox::ProjectSandbox;
use crate::schema::{Diagnostic, EvidenceReport, MANIFEST_FILENAME, Severity, sha256_file};
use std::path::Path;

/// Runs full independent verification across manifest, EDA schematic/PCB,
/// mechanical CAD STL/3MF meshes, firmware spec, and fabrication bundle freshness.
pub fn run_check(sandbox: &ProjectSandbox) -> MakeyResult<EvidenceReport> {
    run_check_impl(sandbox, true)
}

/// Runs all EDA/CAD/bundle content checks while skipping export staleness
/// (used immediately prior to `makey export`).
pub fn run_check_without_staleness(sandbox: &ProjectSandbox) -> MakeyResult<EvidenceReport> {
    run_check_impl(sandbox, false)
}

fn run_check_impl(sandbox: &ProjectSandbox, check_staleness: bool) -> MakeyResult<EvidenceReport> {
    let (manifest_path, manifest) = load_manifest(sandbox)?;
    let mut report = EvidenceReport::new("check", sandbox.root_display(), manifest.revision);
    report
        .input_hashes
        .insert(MANIFEST_FILENAME.to_string(), sha256_file(&manifest_path)?);
    report.tool_versions = probe_external_tools();

    verify_eda(sandbox, &manifest, &mut report)?;
    let mesh_stats = verify_cad(sandbox, &manifest, &mut report)?;
    verify_bundle_files(sandbox, &manifest, check_staleness, &mut report)?;

    if manifest.firmware.states.is_empty() {
        report.push_diag(Diagnostic {
            severity: Severity::Error,
            code: "FW_MISSING_STATES".to_string(),
            design_object: "firmware.states".to_string(),
            message: "Firmware behavior defines zero deterministic states.".to_string(),
            evidence: "states=[]".to_string(),
            remediation: "Declare intended device states and test criteria.".to_string(),
        });
    }
    if let Some(fw_rel) = &manifest.artifacts.firmware_src {
        let p = sandbox.resolve_existing(Path::new(fw_rel))?;
        report.input_hashes.insert(fw_rel.clone(), sha256_file(&p)?);
    }

    report.assumptions.push(
        "Simulated/offline verification only; DRC/structural passes do not certify physical safety, RF compliance, or bench bring-up.".to_string(),
    );
    report.coverage_limits.push(
        "Physical bench testing with current-limited power requires separate explicit hardware authorization.".to_string(),
    );

    report.data = serde_json::json!({
        "project_id": manifest.project_id,
        "selected_architecture": manifest.selected_architecture,
        "mesh_stats": mesh_stats,
        "diagnostic_count": report.diagnostics.len(),
    });
    report.recompute_status();
    Ok(report)
}
