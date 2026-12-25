use crate::doctor::probe_external_tools;
use crate::error::MakeyResult;
use crate::ledger::load_manifest;
use crate::sandbox::ProjectSandbox;
use crate::schema::{
    CheckStatus, Diagnostic, EvidenceReport, MANIFEST_FILENAME, Severity, sha256_file,
};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct ArchitectureComparison {
    pub id: String,
    pub title: String,
    pub custom_pcb: bool,
    pub estimated_unit_cost_usd: f64,
    pub part_count: usize,
    pub assembly_complexity: String,
    pub turnaround_days_range: [u32; 2],
    pub selected: bool,
    pub justification: String,
}

/// Evaluates declared architecture alternatives (no-PCB baseline vs custom
/// carrier) so makers avoid unnecessary custom PCBs.
pub fn run_plan(sandbox: &ProjectSandbox) -> MakeyResult<EvidenceReport> {
    let (manifest_path, manifest) = load_manifest(sandbox)?;
    let mut report = EvidenceReport::new("plan", sandbox.root_display(), manifest.revision);
    report
        .input_hashes
        .insert(MANIFEST_FILENAME.to_string(), sha256_file(&manifest_path)?);
    report.tool_versions = probe_external_tools();

    if manifest.architectures.is_empty() {
        report.push_diag(Diagnostic {
            severity: Severity::Warn,
            code: "PLAN_NO_ALTERNATIVES".to_string(),
            design_object: "architectures".to_string(),
            message: "No baseline vs custom hardware comparison recorded.".to_string(),
            evidence: "architectures list is empty".to_string(),
            remediation: "Add at least one off-the-shelf baseline architecture option.".to_string(),
        });
    }

    let selected_exists = manifest
        .architectures
        .iter()
        .any(|a| a.id == manifest.selected_architecture);
    if !manifest.architectures.is_empty() && !selected_exists {
        report.push_diag(Diagnostic {
            severity: Severity::Error,
            code: "PLAN_UNKNOWN_SELECTED_ARCH".to_string(),
            design_object: "selected_architecture".to_string(),
            message: format!(
                "selected_architecture '{}' not found in architectures list",
                manifest.selected_architecture
            ),
            evidence: manifest.selected_architecture.clone(),
            remediation: "Select one of the declared architecture ids.".to_string(),
        });
    }

    let comparisons: Vec<ArchitectureComparison> = manifest
        .architectures
        .iter()
        .map(|a| ArchitectureComparison {
            id: a.id.clone(),
            title: a.title.clone(),
            custom_pcb: a.custom_pcb,
            estimated_unit_cost_usd: a.estimated_unit_cost_usd,
            part_count: a.part_count,
            assembly_complexity: a.assembly_complexity.clone(),
            turnaround_days_range: a.turnaround_days_range,
            selected: a.id == manifest.selected_architecture,
            justification: a.justification.clone(),
        })
        .collect();

    let baseline = comparisons.iter().find(|c| !c.custom_pcb);
    let selected = comparisons.iter().find(|c| c.selected);
    let cost_delta = match (baseline, selected) {
        (Some(b), Some(s)) => {
            Some(((s.estimated_unit_cost_usd - b.estimated_unit_cost_usd) * 100.0).round() / 100.0)
        }
        _ => None,
    };

    if let (Some(b), Some(s)) = (baseline, selected)
        && s.custom_pcb
        && s.justification.trim().is_empty()
    {
        report.push_diag(Diagnostic {
            severity: Severity::Error,
            code: "PLAN_UNJUSTIFIED_CUSTOM_PCB".to_string(),
            design_object: s.id.clone(),
            message: format!(
                "Custom PCB '{}' selected over baseline '{}' without written justification.",
                s.id, b.id
            ),
            evidence: "empty justification".to_string(),
            remediation: "Document why off-the-shelf module baseline cannot satisfy requirements."
                .to_string(),
        });
    }

    if report.status == CheckStatus::Pass {
        report.assumptions.push(
            "Baseline off-the-shelf modules are always compared against custom PCB options before fabrication.".to_string(),
        );
    }

    report.data = serde_json::json!({
        "selected_architecture": manifest.selected_architecture,
        "cost_delta_vs_baseline_usd": cost_delta,
        "comparisons": comparisons,
    });
    Ok(report)
}
